use crate::{
   HookError,
   Result,
};

extern "C" {
   fn mach_thread_self() -> u32;
   fn task_threads(target_task: u32, act_list: *mut *mut u32, act_list_cnt: *mut u32) -> i32;
   fn thread_suspend(target_act: u32) -> i32;
   fn thread_resume(target_act: u32) -> i32;
   fn thread_get_state(
      target_act: u32,
      flavor: i32,
      old_state: *mut u32,
      old_state_cnt: *mut u32,
   ) -> i32;
   fn mach_port_deallocate(task: u32, name: u32) -> i32;
   fn vm_deallocate(target_task: u32, address: usize, size: usize) -> i32;
}

#[cfg(target_arch = "aarch64")]
unsafe fn thread_pc_and_lr(th: u32) -> Option<(usize, usize)> {
   const ARM_THREAD_STATE64: i32 = 6;
   const PTR_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
   #[repr(C)]
   struct ArmThreadState64 {
      x:    [u64; 29],
      fp:   u64,
      lr:   u64,
      sp:   u64,
      pc:   u64,
      cpsr: u32,
      pad:  u32,
   }
   let mut state: ArmThreadState64 = unsafe { std::mem::zeroed() };
   let mut count = (std::mem::size_of::<ArmThreadState64>() / std::mem::size_of::<u32>()) as u32;
   let kr = unsafe {
      thread_get_state(
         th,
         ARM_THREAD_STATE64,
         (&mut state as *mut ArmThreadState64).cast::<u32>(),
         &mut count,
      )
   };
   if kr != 0 {
      return None;
   }
   Some((
      (state.pc & PTR_MASK) as usize,
      (state.lr & PTR_MASK) as usize,
   ))
}

#[cfg(target_arch = "x86_64")]
unsafe fn thread_pc_and_lr(th: u32) -> Option<(usize, usize)> {
   const X86_THREAD_STATE64: i32 = 4;
   #[repr(C)]
   struct X86ThreadState64 {
      rax:    u64,
      rbx:    u64,
      rcx:    u64,
      rdx:    u64,
      rdi:    u64,
      rsi:    u64,
      rbp:    u64,
      rsp:    u64,
      r8:     u64,
      r9:     u64,
      r10:    u64,
      r11:    u64,
      r12:    u64,
      r13:    u64,
      r14:    u64,
      r15:    u64,
      rip:    u64,
      rflags: u64,
      cs:     u64,
      fs:     u64,
      gs:     u64,
   }
   let mut state: X86ThreadState64 = unsafe { std::mem::zeroed() };
   let mut count = (std::mem::size_of::<X86ThreadState64>() / std::mem::size_of::<u32>()) as u32;
   let kr = unsafe {
      thread_get_state(
         th,
         X86_THREAD_STATE64,
         (&mut state as *mut X86ThreadState64).cast::<u32>(),
         &mut count,
      )
   };
   if kr != 0 {
      return None;
   }
   Some((state.rip as usize, 0))
}

/// Checks whether a parked thread's `pc` or `lr` falls inside `[target,
/// patch_end)`. Checking `lr` prevents resuming a thread paused inside an
/// outlined prologue helper (`bl`) whose return address points into the
/// overwritten prologue bytes.
fn addr_conflicts(pc: usize, lr: usize, target: usize, patch_end: usize) -> bool {
   (pc >= target && pc < patch_end) || (lr >= target && lr < patch_end)
}

/// Threads that may start while the others are being suspended.
const SPARE_THREADS: usize = 64;

pub(super) struct ParkedThreads {
   task:    u32,
   threads: Vec<u32>,
}

impl ParkedThreads {
   /// Suspends all other threads in the task while a `__TEXT` page briefly
   /// loses `X` and verifies no parked thread's PC lies inside `[target, target
   /// + patch_len)`.
   ///
   /// Pre-allocates `Vec` storage *before* suspending any sibling thread (and
   /// `Drop` resumes all threads *before* `Vec` deallocates), preventing
   /// heap-lock deadlocks.
   pub(super) unsafe fn suspend_others(task: u32, target: usize, patch_len: usize) -> Result<Self> {
      let patch_end = target.saturating_add(patch_len);

      for _attempt in 0..8 {
         let mut parked = Self {
            task,
            threads: Vec::new(),
         };
         let conflict = !unsafe { parked.suspend_all(target)? }
            || parked.threads.iter().any(|&th| {
               unsafe { thread_pc_and_lr(th) }
                  .is_some_and(|(pc, lr)| addr_conflicts(pc, lr, target, patch_end))
            });
         if !conflict {
            return Ok(parked);
         }
         // Resume all threads before yielding and retrying.
         drop(parked);
         std::thread::yield_now();
      }

      Err(HookError::Busy { addr: target })
   }

   /// Returns `false` when new threads kept coming.
   unsafe fn suspend_all(&mut self, target: usize) -> Result<bool> {
      // A thread may start another one until it is suspended itself.
      for _pass in 0..8 {
         if !unsafe { self.suspend_new(target)? } {
            return Ok(true);
         }
      }
      Ok(false)
   }

   /// Suspends the threads that still run. Returns whether there were any.
   unsafe fn suspend_new(&mut self, target: usize) -> Result<bool> {
      let mut list: *mut u32 = std::ptr::null_mut();
      let mut count: u32 = 0;
      let kr = unsafe { task_threads(self.task, &mut list, &mut count) };
      if kr != 0 {
         return Err(HookError::MemoryProtect {
            addr: target,
            code: kr,
         });
      }
      if list.is_null() {
         return Ok(false);
      }
      if self.threads.is_empty() {
         // The others still run, so none of them holds the heap lock for good.
         self.threads.reserve(count as usize + SPARE_THREADS);
      }
      let me = unsafe { mach_thread_self() };
      let mut found = false;
      let slice = unsafe { std::slice::from_raw_parts(list, count as usize) };
      for &th in slice {
         let runs = th != me && !self.threads.contains(&th);
         found |= runs;
         if runs
            && self.threads.len() < self.threads.capacity()
            && unsafe { thread_suspend(th) } == 0
         {
            self.threads.push(th);
         } else {
            // Every listing hands out one more reference.
            unsafe { mach_port_deallocate(self.task, th) };
         }
      }
      unsafe {
         mach_port_deallocate(self.task, me);
         vm_deallocate(
            self.task,
            list as usize,
            (count as usize) * std::mem::size_of::<u32>(),
         );
      }
      Ok(found)
   }
}

impl Drop for ParkedThreads {
   fn drop(&mut self) {
      // Runs before `self.threads` drops, so every sibling thread is resumed
      // before `free`.
      for &th in &self.threads {
         unsafe {
            thread_resume(th);
            mach_port_deallocate(self.task, th);
         }
      }
   }
}

#[cfg(test)]
mod tests {
   use std::{
      sync::atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
      thread,
      time::{
         Duration,
         Instant,
      },
   };

   use super::{
      ParkedThreads,
      addr_conflicts,
   };
   use crate::memory::{
      macos::{
         lock_patch,
         mach_task_self_,
      },
      test_lock,
   };

   #[test]
   fn threads_that_start_meanwhile_stand_still_too() {
      static WORK: AtomicU64 = AtomicU64::new(0);

      let _serial = test_lock();
      let _patch = lock_patch();
      let stop = AtomicBool::new(false);
      let mut moved = 0;
      thread::scope(|scope| {
         scope.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
               let short = thread::spawn(|| {
                  for _ in 0..10_000 {
                     WORK.fetch_add(1, Ordering::Relaxed);
                  }
               });
               let _ = short.join();
            }
         });
         for _ in 0..500 {
            // SAFETY: Only this thread runs until `parked` is dropped, and it
            // neither allocates nor takes a lock.
            let parked = unsafe { ParkedThreads::suspend_others(mach_task_self_, 0x1000, 16) };
            let before = WORK.load(Ordering::Relaxed);
            let began = Instant::now();
            while began.elapsed() < Duration::from_micros(100) {}
            moved += u32::from(parked.is_ok() && WORK.load(Ordering::Relaxed) != before);
            drop(parked);
            thread::yield_now();
         }
         stop.store(true, Ordering::Relaxed);
      });
      // Listing the threads once lets one through more than every other time. A
      // thread whose creator stopped inside the kernel can still slip through.
      assert!(moved <= 10, "{moved} of 500");
   }

   #[test]
   fn addr_conflicts_catches_both_pc_and_lr_inside_patch_range() {
      let target = 0x1_0000_1000usize;
      let patch_end = target + 16;
      // Clean PC and LR outside the patched prologue.
      assert!(!addr_conflicts(
         target + 0x40,
         target - 4,
         target,
         patch_end
      ));
      // PC directly inside the patched prologue.
      assert!(addr_conflicts(target + 4, 0, target, patch_end));
      // PC inside an outlined prologue helper while LR points to `target + 8`.
      assert!(addr_conflicts(0x1_0000_9070, target + 8, target, patch_end));
      // Boundary: `patch_end` itself is the first unpatched instruction.
      assert!(!addr_conflicts(patch_end, patch_end, target, patch_end));
   }
}
