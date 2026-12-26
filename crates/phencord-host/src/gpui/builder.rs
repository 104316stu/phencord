//! Core GPUI `Builder` struct and low-level `RawDiv` container, flex, scroll,
//! and mouse primitives.

use std::ffi::c_void;

use super::{
   actions::{
      Action,
      box_ptr_for_action,
   },
   callbacks::{
      ACTION_MD_VTBL,
      BACKDROP_MD_VTBL,
      LEFT_MD_VTBL,
      RIGHT_MD_VTBL,
   },
   press::{
      KEEP_VTBL,
      PRESS_VTBL,
      RELEASE_VTBL,
   },
   raw_div::{
      RawAnyElement,
      RawButton,
      RawDiv,
      RawImg,
      RcFnVtbl,
      SharedString,
      intern,
   },
   style::{
      ALIGN_CENTER,
      FLEX_WRAP,
      JUSTIFY_SPACE_BETWEEN,
      OVERFLOW_HIDDEN,
      OVERFLOW_SCROLL,
      StyleMut,
      gpui_frac,
      gpui_px,
   },
   symbols::{
      DivChildImgFn,
      GpuiSymbols,
   },
};
use crate::theme_hook::LivePalette;

pub(super) struct Builder {
   pub(super) sym: &'static GpuiSymbols,
   pub(super) pal: LivePalette,
}

/// Static element ID literal passed to `img_into_element` (writes
/// `SharedString::Static`, so it must never reference a transient buffer).
pub(super) const UI_IMG_ELEMENT_ID: &str = "phencord-ui-img";
/// Static element ID literal for theme `::before` / `::after` `content: url()`
/// images (prefixed with `THEME_PSEUDO_ID_PREFIX`).
pub(super) const THEME_PSEUDO_IMG_ID: &str = "phencord-theme-pseudo-img";

/// Clamps image dimensions into `4.0..=512.0` (non-finite -> `16.0`) and corner
/// radius into `0.0..=size * 0.5` (non-finite -> `0.0`).
#[inline]
pub(super) fn clamp_img_metrics(size_px: f32, radius_px: f32) -> (f32, f32) {
   let size = if size_px.is_finite() {
      size_px.clamp(4.0, 1024.0)
   } else {
      16.0
   };
   let radius = if radius_px.is_finite() {
      radius_px.clamp(0.0, size * 0.5)
   } else {
      0.0
   };
   (size, radius)
}

/// Changes the style of a `Div` of Discord.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
pub(super) unsafe fn style_live_div(div: *mut RawDiv, f: impl FnOnce(&mut StyleMut<'_>)) -> bool {
   let Some((style_mut, st)) = super::symbols::SYMBOLS
      .get()
      .and_then(|s| s.div_style_mut.zip(s.style))
   else {
      return false;
   };
   // SAFETY: per the contract; `div_style_mut` returns the valid, unique style
   // of `div`.
   unsafe {
      let ptr = style_mut(div);
      if ptr.is_null() {
         return false;
      }
      f(&mut StyleMut::new(ptr, st));
   }
   true
}

/// Adds a listener to the ones of `div` at `vec_off`.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet, `vec_off` one of the
/// offsets in `sym` or `None`, and `data` what `vtbl` expects, for good.
unsafe fn listen_on(
   sym: &GpuiSymbols,
   div: *mut RawDiv,
   vec_off: Option<usize>,
   data: *const c_void,
   vtbl: &'static RcFnVtbl,
) {
   let (Some(inter_fn), Some(vec_off), Some(grow_fn)) =
      (sym.div_interactivity, vec_off, sym.raw_vec_grow)
   else {
      return;
   };
   // SAFETY: per the contract; there is a `Vec` of fat pointers at `vec_off`.
   unsafe {
      let inter = inter_fn(div);
      if inter.is_null() {
         return;
      }
      let vec_ptr = inter.add(vec_off);
      let cap = vec_ptr.cast::<usize>().read_unaligned();
      let len = vec_ptr.add(0x10).cast::<usize>().read_unaligned();
      if len == cap {
         grow_fn(vec_ptr.cast());
      }
      let buf = vec_ptr
         .add(0x08)
         .cast::<*mut [*const c_void; 2]>()
         .read_unaligned();
      if !buf.is_null() {
         buf.add(len).write([data, (vtbl as *const RcFnVtbl).cast()]);
         vec_ptr.add(0x10).cast::<usize>().write_unaligned(len + 1);
      }
   }
}

/// Runs `action` when the button is pressed on a `Div` of Discord and let go
/// there.
///
/// # Safety
/// `div` must be a live `Div` that is not laid out yet.
pub(super) unsafe fn click_live_div(div: *mut RawDiv, action: Action) {
   let Some(sym) = super::symbols::SYMBOLS.get() else {
      return;
   };
   if sym.mouse_down_vec_off.is_none() || sym.mouse_up_vec_off.is_none() {
      return;
   }
   let data = box_ptr_for_action(action).cast();
   // SAFETY: forwarded contract; the action is never freed.
   unsafe {
      listen_on(sym, div, sym.mouse_down_vec_off, data, &PRESS_VTBL);
      listen_on(sym, div, sym.mouse_up_vec_off, data, &RELEASE_VTBL);
   }
}

impl Builder {
   pub(super) fn new(sym: &'static GpuiSymbols) -> Self {
      Self {
         sym,
         pal: crate::theme_hook::live_palette(),
      }
   }

   pub(super) fn raw_div(&self) -> RawDiv {
      let mut d = RawDiv::zeroed();
      unsafe { (self.sym.div_new)(&raw mut d, self.sym.caller_loc) };
      d
   }

   pub(super) fn flex(&self, mut d: RawDiv) -> RawDiv {
      let mut out = RawDiv::zeroed();
      unsafe { (self.sym.div_flex)(&raw mut out, &raw mut d) };
      out
   }

   pub(super) fn flex_col(&self, mut d: RawDiv) -> RawDiv {
      let mut out = RawDiv::zeroed();
      unsafe { (self.sym.div_flex_col)(&raw mut out, &raw mut d) };
      out
   }

   pub(super) fn style_div(&self, mut d: RawDiv, f: impl FnOnce(&mut StyleMut<'_>)) -> RawDiv {
      if let (Some(style_mut), Some(st)) = (self.sym.div_style_mut, self.sym.style) {
         let ptr = unsafe { style_mut(&raw mut d) };
         if !ptr.is_null() {
            // SAFETY: `div_style_mut` returned a valid unique `&mut
            // StyleRefinement` inside `d`.
            let mut style = unsafe { StyleMut::new(ptr, st) };
            f(&mut style);
         }
      }
      d
   }

   /// How `d` looks while the mouse is over it. Discord draws anew for the
   /// mouse only what has an id: the same in each frame, once per parent.
   pub(super) fn hover(&self, d: RawDiv, id: &str, f: impl FnOnce(&mut StyleMut<'_>)) -> RawDiv {
      let mut d = self.with_id(d, id);
      if let (Some(inter_fn), Some(st)) = (self.sym.div_interactivity, self.sym.style) {
         // SAFETY: `d` is a live `Div` of this frame.
         let inter = unsafe { inter_fn(&raw mut d) };
         if !inter.is_null() {
            // SAFETY: `inter` is its live `Interactivity`.
            if let Some((ptr, limit)) = unsafe { crate::ui_tap::own_hover_style(inter) } {
               // SAFETY: `ptr` is the `StyleRefinement` that `d` owns, of
               // `limit` bytes.
               let mut style = unsafe { StyleMut::new(ptr, st) };
               style.set_style_limit(limit);
               f(&mut style);
            }
         }
      }
      d
   }

   /// What programs that read the screen call `d`.
   pub(super) fn label(&self, mut d: RawDiv, label: &'static str) -> RawDiv {
      if let Some(inter_fn) = self.sym.div_interactivity {
         // SAFETY: `d` is a live `Div` of this frame.
         let inter = unsafe { inter_fn(&raw mut d) };
         if !inter.is_null() {
            // SAFETY: `inter` is its live `Interactivity`.
            unsafe { crate::ui_tap::own_label(inter, label) };
         }
      }
      d
   }

   pub(super) fn push_div(&self, mut parent: RawDiv, mut child: RawDiv) -> RawDiv {
      let mut out = RawDiv::zeroed();
      unsafe { (self.sym.div_child_div)(&raw mut out, &raw mut parent, &raw mut child) };
      out
   }

   pub(super) fn push_any(&self, mut parent: RawDiv, mut elem: RawAnyElement) -> RawDiv {
      if let Some(push) = self.sym.div_push_any {
         unsafe { push(parent.as_mut_ptr().add(0x40).cast(), &raw mut elem) };
      }
      parent
   }

   pub(super) fn with_id(&self, mut d: RawDiv, id: &str) -> RawDiv {
      if let Some(div_id) = self.sym.div_id {
         let s = intern(id);
         let mut out = RawDiv::zeroed();
         unsafe { div_id(&raw mut out, &raw mut d, s.as_ptr(), s.len()) };
         return out;
      }
      d
   }

   pub(super) fn occlude(&self, mut d: RawDiv) -> RawDiv {
      if let (Some(inter_fn), Some(off)) = (
         self.sym.div_interactivity,
         self.sym.interactivity_occlude_off,
      ) {
         let inter = unsafe { inter_fn(&raw mut d) };
         if !inter.is_null() {
            unsafe { *inter.add(off) = 1 };
         }
      }
      d
   }

   fn on_mouse_down_data(&self, d: RawDiv, data: *const c_void, vtbl: &'static RcFnVtbl) -> RawDiv {
      self.listen(d, self.sym.mouse_down_vec_off, data, vtbl)
   }

   /// Adds a listener with a value of its own, which Discord frees with it.
   /// `vtbl` must expect a `T`.
   pub(super) fn on_mouse_down_value<T: Copy>(
      &self,
      d: RawDiv,
      value: T,
      vtbl: &'static RcFnVtbl,
   ) -> RawDiv {
      if self.sym.mouse_down_vec_off.is_none() {
         return d;
      }
      let Some(data) = crate::ui_tap::alloc_raw(size_of::<T>(), align_of::<T>()) else {
         return d;
      };
      // SAFETY: just allocated with the layout of `T`.
      unsafe { data.cast::<T>().write(value) };
      self.on_mouse_down_data(d, data.cast(), vtbl)
   }

   /// Adds a listener to the ones at `vec_off`.
   fn listen(
      &self,
      mut d: RawDiv,
      vec_off: Option<usize>,
      data: *const c_void,
      vtbl: &'static RcFnVtbl,
   ) -> RawDiv {
      // SAFETY: `d` is a live `Div` of this builder.
      unsafe { listen_on(self.sym, &raw mut d, vec_off, data, vtbl) };
      d
   }

   fn on_mouse_down_vtable(&self, d: RawDiv, vtbl: &'static RcFnVtbl) -> RawDiv {
      self.on_mouse_down_data(d, std::ptr::dangling::<c_void>(), vtbl)
   }

   pub(super) fn on_mouse_down_action(&self, d: RawDiv, action: Action) -> RawDiv {
      let ptr = box_ptr_for_action(action);
      self.on_mouse_down_data(d, ptr.cast(), &ACTION_MD_VTBL)
   }

   /// Runs `action` when the button is pressed on `d` and let go there.
   pub(super) fn on_click_action(&self, d: RawDiv, action: Action) -> RawDiv {
      if self.sym.mouse_up_vec_off.is_none() {
         return self.on_left_mouse_down_action(d, action);
      }
      let ptr = box_ptr_for_action(action).cast();
      let d = self.on_mouse_down_data(d, ptr, &PRESS_VTBL);
      self.listen(d, self.sym.mouse_up_vec_off, ptr, &RELEASE_VTBL)
   }

   pub(super) fn on_left_mouse_down_action(&self, d: RawDiv, action: Action) -> RawDiv {
      let ptr = box_ptr_for_action(action);
      self.on_mouse_down_data(d, ptr.cast(), &LEFT_MD_VTBL)
   }

   pub(super) fn on_right_mouse_down_action(&self, d: RawDiv, action: Action) -> RawDiv {
      let ptr = box_ptr_for_action(action);
      self.on_mouse_down_data(d, ptr.cast(), &RIGHT_MD_VTBL)
   }

   /// Lets a press of the left button on `d` do nothing at all. The mouse still
   /// hovers over what is below, unlike with `occlude`.
   pub(super) fn keep_presses(&self, d: RawDiv) -> RawDiv {
      self.on_mouse_down_vtable(d, &KEEP_VTBL)
   }

   pub(super) fn on_mouse_down_close(&self, d: RawDiv) -> RawDiv {
      self.on_mouse_down_vtable(d, &BACKDROP_MD_VTBL)
   }

   /// Validates URL/symbols and constructs the native `RawImg` handle strictly
   /// before allocating a `RawDiv` so failure never leaks Discord-heap state.
   /// Without a size it is as wide as what it is in.
   fn prepare_img(
      &self,
      id: &'static str,
      url: &str,
      size: Option<[f32; 2]>,
      radius_px: f32,
   ) -> Option<(
      unsafe extern "C" fn(*mut RawDiv, *mut RawDiv, *mut RawImg) -> *mut RawDiv,
      RawImg,
   )> {
      if url.is_empty() {
         return None;
      }
      let (Some(from_url), Some(into_elem), Some(child_img), Some(st)) = (
         self.sym.img_from_url,
         self.sym.img_into_element,
         self.sym.div_child_img,
         self.sym.style,
      ) else {
         return None;
      };
      let [width, height] = size.unwrap_or([1024.0; 2]);
      let (width, _) = clamp_img_metrics(width, 0.0);
      let (height, radius) = clamp_img_metrics(height, radius_px);
      let handle = unsafe { from_url(url.as_ptr(), url.len()) };
      if handle.is_null() {
         return None;
      }
      let mut raw_img = RawImg::zeroed();
      unsafe {
         into_elem(&raw mut raw_img, handle, id.as_ptr(), id.len());
         // `StyleRefinement` is embedded inline at offset 0 of `gpui::Img`.
         let mut style = StyleMut::new(raw_img.as_mut_ptr(), st);
         match size {
            Some(_) => style.size(gpui_px(width), gpui_px(height)),
            None => style.width(gpui_frac(1.0)),
         }
         style.corner_radii(radius, radius, radius, radius);
         style.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      }
      Some((child_img, raw_img))
   }

   /// Builds a new `RawDiv` containing a native GPUI `Img` for `url`, calling
   /// `self.raw_div()` strictly after `img_from_url` succeeds so no `RawDiv`
   /// leaks on missing symbols or null handles.
   pub(super) fn new_img_div(
      &self,
      id: &'static str,
      url: &str,
      size_px: f32,
      radius_px: f32,
   ) -> Option<RawDiv> {
      self.new_img_div_of(id, url, [size_px; 2], radius_px)
   }

   /// [`Self::new_img_div`] with a width and height of its own.
   pub(super) fn new_img_div_of(
      &self,
      id: &'static str,
      url: &str,
      size: [f32; 2],
      radius_px: f32,
   ) -> Option<RawDiv> {
      self.img_div(id, url, Some(size), radius_px)
   }

   /// [`Self::new_img_div`] for an image as wide as what it is in.
   pub(super) fn new_wide_img_div(
      &self,
      id: &'static str,
      url: &str,
      radius_px: f32,
   ) -> Option<RawDiv> {
      let image = self.img_div(id, url, None, radius_px)?;
      Some(self.style_div(image, |s| s.width(gpui_frac(1.0))))
   }

   fn img_div(
      &self,
      id: &'static str,
      url: &str,
      size: Option<[f32; 2]>,
      radius_px: f32,
   ) -> Option<RawDiv> {
      let (child_img, mut raw_img) = self.prepare_img(id, url, size, radius_px)?;
      let mut parent = self.raw_div();
      let mut out = RawDiv::zeroed();
      unsafe { child_img(&raw mut out, &raw mut parent, &raw mut raw_img) };
      Some(out)
   }

   /// Renders a native GPUI `Img` from an `https://` URL directly into `parent`
   /// without interning `url` or `id`.
   #[cfg(test)]
   pub(super) fn push_img_url(
      &self,
      mut parent: RawDiv,
      id: &'static str,
      url: &str,
      size_px: f32,
      radius_px: f32,
   ) -> Option<RawDiv> {
      let (child_img, mut raw_img) = self.prepare_img(id, url, Some([size_px; 2]), radius_px)?;
      let mut out = RawDiv::zeroed();
      unsafe { child_img(&raw mut out, &raw mut parent, &raw mut raw_img) };
      Some(out)
   }

   /// Prepares a local-file `RawImg` for a theme `::before` / `::after`
   /// `content: url(...)` rule before allocating its outer `RawDiv`.
   pub(super) fn prepare_pseudo_file_img(
      &self,
      path: &str,
      style: &phencord_themes::ElementStyle,
   ) -> Option<(DivChildImgFn, RawImg)> {
      self.prepare_pseudo_file_img_with(path, style, |img_style| {
         img_style.size(gpui_frac(1.0), gpui_frac(1.0));
         if !style.corner_radii.is_empty() {
            img_style.write_corner_radii(&style.corner_radii);
         }
         img_style.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      })
   }

   /// Prepares a local-file `RawImg` for a theme `::before` / `::after` rule
   /// with custom inline `StyleRefinement` configuration (used by lying snow
   /// stretches).
   ///
   /// Applies `object-fit` (defaulting to CSS `fill`) strictly when sigscan
   /// proved the handle field offset and discriminants on this Discord build;
   /// otherwise silently leaves Discord's default fit untouched.
   pub(super) fn prepare_pseudo_file_img_with(
      &self,
      path: &str,
      style: &phencord_themes::ElementStyle,
      configure_img: impl FnOnce(&mut StyleMut<'_>),
   ) -> Option<(DivChildImgFn, RawImg)> {
      if !super::file_img::can_convert(path) {
         return None;
      }
      let (Some(from_url), Some(into_elem), Some(child_img), Some(st), Some(kind)) = (
         self.sym.img_from_url,
         self.sym.img_into_element,
         self.sym.div_child_img,
         self.sym.style,
         self.sym.img_file_kind,
      ) else {
         return None;
      };
      // SAFETY: `path` stays alive for the call; `img_from_url` copies it into
      // a fresh counted handle.
      let handle = unsafe { from_url(path.as_ptr(), path.len()) };
      // SAFETY: `handle` is freshly allocated and exclusively owned;
      // `address_to_file` validates strong==1, weak==1, alignment, and text
      // before mutating it in place.
      if handle.is_null() || !unsafe { super::file_img::address_to_file(handle, path, kind) } {
         return None;
      }
      if let Some(fit) = self.sym.img_object_fit {
         let byte = match style
            .object_fit
            .unwrap_or(phencord_themes::ObjectFitVal::Fill)
         {
            phencord_themes::ObjectFitVal::Fill => fit.fill,
            phencord_themes::ObjectFitVal::Contain => fit.contain,
            phencord_themes::ObjectFitVal::Cover => fit.cover,
         };
         // SAFETY: `address_to_file` verified unique ownership (`strong == 1 &&
         // weak == 1`) of `handle`, and `fit.handle_off` was proved by sigscan
         // against this Discord binary.
         unsafe { *handle.cast::<u8>().add(fit.handle_off) = byte };
      }
      let mut raw_img = RawImg::zeroed();
      // SAFETY: `raw_img` starts with `StyleRefinement` at offset 0 and
      // `THEME_PSEUDO_IMG_ID` is `'static`.
      unsafe {
         into_elem(
            &raw mut raw_img,
            handle,
            THEME_PSEUDO_IMG_ID.as_ptr(),
            THEME_PSEUDO_IMG_ID.len(),
         );
         let mut img_style = StyleMut::new(raw_img.as_mut_ptr(), st);
         configure_img(&mut img_style);
      }
      Some((child_img, raw_img))
   }

   /// A picture from a file on this computer, `None` when this build of Discord
   /// has no way to show one.
   pub(super) fn file_img(&self, id: &'static str, path: &str, size: [f32; 2]) -> Option<RawDiv> {
      self.file_img_of(id, path, size.map(gpui_px), false)
   }

   /// The same as wide as its place, the picture is stretched to it.
   pub(super) fn wide_file_img(&self, id: &'static str, path: &str, height: f32) -> Option<RawDiv> {
      self.file_img_of(id, path, [gpui_frac(1.0), gpui_px(height)], true)
   }

   fn file_img_of(
      &self,
      id: &'static str,
      path: &str,
      size: [u64; 2],
      stretch: bool,
   ) -> Option<RawDiv> {
      if !super::file_img::can_convert(path) {
         return None;
      }
      let (Some(from_url), Some(into_elem), Some(child_img), Some(st), Some(kind)) = (
         self.sym.img_from_url,
         self.sym.img_into_element,
         self.sym.div_child_img,
         self.sym.style,
         self.sym.img_file_kind,
      ) else {
         return None;
      };
      // Discord's constructor copies the text into a counted string and says it
      // is an address.
      // SAFETY: `path` is alive for the call, the constructor copies it.
      let handle = unsafe { from_url(path.as_ptr(), path.len()) };
      // SAFETY: `handle` is new, nobody else has seen it.
      if handle.is_null() || !unsafe { super::file_img::address_to_file(handle, path, kind) } {
         return None;
      }
      if let Some(fit) = self.sym.img_object_fit.filter(|_| stretch) {
         // SAFETY: `address_to_file` has seen that the handle is ours alone,
         // and the scanner has proved where it keeps its fit.
         unsafe { *handle.cast::<u8>().add(fit.handle_off) = fit.fill };
      }
      let mut raw_img = RawImg::zeroed();
      let mut parent = self.raw_div();
      if stretch {
         parent = self.style_div(parent, |s| s.width(gpui_frac(1.0)));
      }
      let mut out = RawDiv::zeroed();
      // SAFETY: the same calls as in `prepare_img`.
      unsafe {
         into_elem(&raw mut raw_img, handle, id.as_ptr(), id.len());
         let mut style = StyleMut::new(raw_img.as_mut_ptr(), st);
         style.size(size[0], size[1]);
         child_img(&raw mut out, &raw mut parent, &raw mut raw_img);
      }
      Some(out)
   }

   pub(super) fn push_stateful_div(&self, parent: RawDiv, mut child: RawDiv) -> RawDiv {
      if let (Some(st_any), Some(_)) = (self.sym.stateful_into_any, self.sym.div_push_any) {
         let mut any = std::mem::MaybeUninit::<RawAnyElement>::zeroed();
         unsafe { st_any(any.as_mut_ptr(), &raw mut child) };
         return self.push_any(parent, unsafe { any.assume_init() });
      }
      self.push_div(parent, child)
   }

   pub(super) fn scroll_v_stack(&self, id: &str, gap_px: f32, pad_v: f32, pad_h: f32) -> RawDiv {
      let d = self.flex_col(self.flex(self.raw_div()));
      let d = self.with_id(d, id);
      self.style_div(d, |s| {
         s.gap(gap_px, gap_px);
         s.width(gpui_frac(1.0));
         s.flex_grow(1.0);
         s.flex_shrink(1.0);
         s.min_height(gpui_px(0.0));
         s.padding(pad_v, pad_h, pad_v, pad_h);
         s.overflow(OVERFLOW_HIDDEN, OVERFLOW_SCROLL);
      })
   }

   pub(super) fn push_button(&self, mut parent: RawDiv, mut btn: RawButton) -> RawDiv {
      if let Some(child_btn) = self.sym.div_child_button {
         let mut out = RawDiv::zeroed();
         unsafe { child_btn(&raw mut out, &raw mut parent, &raw mut btn) };
         return out;
      }
      // Fallback via ActionRow if div_child_button is missing.
      let empty = SharedString::from_static("");
      let mut row = RawDiv::zeroed();
      unsafe {
         (self.sym.action_row)(
            &raw mut row,
            &raw const empty,
            &raw const empty,
            &raw mut btn,
         )
      };
      self.push_div(parent, row)
   }

   pub(super) fn push_str(&self, mut parent: RawDiv, text: &str) -> RawDiv {
      if let Some(child_str) = self.sym.div_child_str {
         let ss = SharedString::from_interned(text);
         let mut out = RawDiv::zeroed();
         unsafe { child_str(&raw mut out, &raw mut parent, &raw const ss) };
         return out;
      }
      self.push_div(parent, self.text_block(text, ""))
   }

   pub(super) fn v_stack(&self, gap_px: f32) -> RawDiv {
      let d = self.flex_col(self.flex(self.raw_div()));
      self.style_div(d, |s| {
         s.gap(gap_px, gap_px);
         s.width(gpui_frac(1.0));
      })
   }

   pub(super) fn h_row_auto(&self, gap_px: f32, wrap: bool) -> RawDiv {
      let d = self.flex(self.raw_div());
      self.style_div(d, |s| {
         s.gap(gap_px, gap_px);
         s.align_items(ALIGN_CENTER);
         if wrap {
            s.flex_wrap(FLEX_WRAP);
         }
      })
   }

   pub(super) fn h_row(&self, gap_px: f32, space_between: bool, wrap: bool) -> RawDiv {
      let d = self.flex(self.raw_div());
      self.style_div(d, |s| {
         s.gap(gap_px, gap_px);
         s.width(gpui_frac(1.0));
         s.align_items(ALIGN_CENTER);
         if space_between {
            s.justify_content(JUSTIFY_SPACE_BETWEEN);
         }
         if wrap {
            s.flex_wrap(FLEX_WRAP);
         }
      })
   }

   pub(super) fn text_block(&self, title: &str, subtitle: &str) -> RawDiv {
      let t = SharedString::from_interned(title);
      let s = SharedString::from_interned(subtitle);
      let mut out = RawDiv::zeroed();
      unsafe { (self.sym.text_block)(&raw mut out, &raw const t, &raw const s) };
      out
   }

   pub(super) fn write_any(&self, mut div: RawDiv, sret: *mut RawAnyElement) {
      unsafe {
         (self.sym.div_into_any)(sret, &raw mut div);
      }
   }

   pub(super) fn div_into_any(&self, div: RawDiv) -> RawAnyElement {
      let mut out = std::mem::MaybeUninit::<RawAnyElement>::zeroed();
      self.write_any(div, out.as_mut_ptr());
      // SAFETY: `write_any` initializes `out` via `div_into_any`.
      unsafe { out.assume_init() }
   }
}
