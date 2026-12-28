#!/usr/bin/env python3
"""Compare ARM64 argument-register signatures of reported Discord Phoenix functions.

For each function RVA reported by `phencord check --json`, this script analyzes which
AAPCS64 argument registers (`x0`-`x8`, `v0`-`v7`) can be read before being written on
some path from function entry, propagating across direct calls (`bl`) and tail calls
(`b`). A difference between two macOS arm64 builds indicates Discord changed a
function's parameters even when the scanner still resolved its address.
"""

from __future__ import annotations

import argparse
import bisect
import json
import mmap
import struct
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Iterable, Iterator

try:
    import capstone as _capstone
    from capstone import arm64_const as _arm64_const

    HAS_CAPSTONE = True
    OP_REG = int(_arm64_const.ARM64_OP_REG)
    OP_MEM = int(_arm64_const.ARM64_OP_MEM)
except ImportError:  # pragma: no cover - covered in environments without capstone
    _capstone = None
    _arm64_const = None
    HAS_CAPSTONE = False
    OP_REG = 1
    OP_MEM = 3

FAT_MAGIC_BE = b"\xca\xfe\xba\xbe"
MH_MAGIC_64_LE = 0xFEEDFACF
CPU_TYPE_ARM64 = 0x0100000C
LC_SEGMENT_64 = 0x19
LC_FUNCTION_STARTS = 0x26

MAX_FUNC_DISASM_BYTES = 0x40000
MAX_OFFSET_SCAN_BYTES = 0x6000
MAX_CALL_DEPTH = 5

# Bit 0..30 = x0..x30 / w0..w30; bit 32..63 = v0..v31 (b/h/s/d/q/v views).
REG_BITS: dict[str, int] = {}
for _i in range(31):
    REG_BITS[f"x{_i}"] = 1 << _i
    REG_BITS[f"w{_i}"] = 1 << _i
for _i in range(32):
    for _prefix in ("b", "h", "s", "d", "q", "v"):
        REG_BITS[f"{_prefix}{_i}"] = 1 << (32 + _i)

GPR_INDEX: dict[str, int] = {}
for _i in range(31):
    GPR_INDEX[f"x{_i}"] = _i
    GPR_INDEX[f"w{_i}"] = _i

DISPLAY_ARGS: tuple[tuple[str, int], ...] = tuple(
    [(f"x{i}", 1 << i) for i in range(9)] + [(f"v{i}", 1 << (32 + i)) for i in range(8)]
)
ARG_MASK: int = sum(bit for _, bit in DISPLAY_ARGS)
CALL_CLOBBER_MASK: int = (
    sum(1 << i for i in range(19))
    | (1 << 30)
    | sum(1 << (32 + i) for i in (*range(8), *range(16, 32)))
)

INDIRECT_CALL_MNEMONICS = frozenset({"blr", "blraa", "blrab", "blraaz", "blrabz"})
COND_REG_BRANCH_MNEMONICS = frozenset({"cbz", "cbnz", "tbz", "tbnz"})
TERMINATOR_MNEMONICS = frozenset({"ret", "retaa", "retab", "brk", "udf"})


@dataclass(frozen=True)
class Segment64:
    vmaddr: int
    vmsize: int
    fileoff: int
    filesize: int


@dataclass(frozen=True)
class AbiEntry:
    field: str
    old_rva: int
    new_rva: int
    old_regs: int
    new_regs: int
    old_offsets: str = ""
    new_offsets: str = ""

    @property
    def changed(self) -> bool:
        return self.old_regs != self.new_regs

    def to_dict(self) -> dict[str, str]:
        return {
            "field": self.field,
            "old_rva": hex(self.old_rva),
            "new_rva": hex(self.new_rva),
            "old_regs": format_arg_regs(self.old_regs),
            "new_regs": format_arg_regs(self.new_regs),
            "old_offsets": self.old_offsets,
            "new_offsets": self.new_offsets,
        }


@dataclass(frozen=True)
class AbiComparison:
    compared: int
    changes: tuple[AbiEntry, ...]
    all_entries: tuple[AbiEntry, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "compared": self.compared,
            "changed_count": len(self.changes),
            "changes": [entry.to_dict() for entry in self.changes],
        }


def format_arg_regs(mask: int) -> str:
    """Format an argument register bitmask as space-separated AAPCS64 names."""
    return " ".join(name for name, bit in DISPLAY_ARGS if mask & bit) or "nothing"


def format_arg_offsets(offsets: dict[int, list[int]]) -> str:
    """Format dereferenced argument offsets as `x0[0 10 71]  x1[8]`."""
    parts = []
    for arg_idx, disps in sorted(offsets.items()):
        hex_disps = " ".join(f"{disp:x}" for disp in disps[:10])
        parts.append(f"x{arg_idx}[{hex_disps}]")
    return "  ".join(parts)


def extract_rva_leaves(value: Any, prefix: str = "") -> Iterator[tuple[str, int]]:
    """Yield `(dotted_path, rva)` for integer `*rva*` leaves in a ScanReport JSON object."""
    if isinstance(value, dict):
        for key, child in value.items():
            next_prefix = prefix if key == "Ok" else (f"{prefix}.{key}" if prefix else key)
            yield from extract_rva_leaves(child, next_prefix)
    elif isinstance(value, list):
        for idx, child in enumerate(value):
            yield from extract_rva_leaves(child, f"{prefix}[{idx}]")
    elif isinstance(value, int) and not isinstance(value, bool):
        leaf_name = prefix.rsplit(".", 1)[-1]
        if "rva" in leaf_name:
            yield prefix, value


def decode_function_starts(buf: memoryview | bytes | mmap.mmap, offset: int, size: int) -> list[int]:
    """Decode Mach-O `LC_FUNCTION_STARTS` ULEB128 delta table into sorted RVAs."""
    if offset < 0 or size < 0 or offset + size > len(buf):
        raise ValueError(f"LC_FUNCTION_STARTS range out of bounds: offset={offset}, size={size}")
    starts: list[int] = []
    addr = 0
    pos = offset
    end = offset + size
    while pos < end:
        delta = 0
        shift = 0
        while True:
            if pos >= end:
                raise ValueError("truncated ULEB128 entry in LC_FUNCTION_STARTS")
            byte = buf[pos]
            pos += 1
            delta |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                break
        if delta == 0 and starts:
            break
        addr += delta
        starts.append(addr)
    return starts


def _find_arm64_slice_offset(buf: memoryview | bytes | mmap.mmap) -> int:
    if len(buf) < 32:
        raise ValueError("Mach-O buffer too small")
    if bytes(buf[:4]) != FAT_MAGIC_BE:
        return 0
    (nfat_arch,) = struct.unpack(">I", buf[4:8])
    if 8 + 20 * nfat_arch > len(buf):
        raise ValueError("truncated Mach-O fat header")
    for idx in range(nfat_arch):
        base = 8 + 20 * idx
        cputype, _, slice_off, _, _ = struct.unpack(">5I", buf[base : base + 20])
        if cputype == CPU_TYPE_ARM64:
            return slice_off
    raise ValueError("universal Mach-O contains no arm64 slice")


def _code_range(buf: memoryview | bytes | mmap.mmap, segment: int, cmdsize: int) -> tuple[int, int] | None:
    """Return the addresses `(start, end)` of the section `__text` of a segment."""
    for pos in range(segment + 72, segment + cmdsize - 79, 80):
        if bytes(buf[pos : pos + 16]).rstrip(b"\0") == b"__text":
            addr, size = struct.unpack("<2Q", buf[pos + 32 : pos + 48])
            return addr, addr + size
    return None


def _default_disassembler() -> Callable[[bytes, int], Iterable[Any]]:
    if not HAS_CAPSTONE or _capstone is None:
        raise RuntimeError(
            "capstone is required to disassemble ARM64 Mach-O binaries; "
            "install with: pip install --require-hashes -r scripts/requirements-abi.txt"
        )
    cs = _capstone.Cs(_capstone.CS_ARCH_ARM64, _capstone.CS_MODE_ARM)
    cs.detail = True
    return cs.disasm


class MachOArm64:
    """Read-only view of an ARM64 Mach-O binary with argument-register analysis."""

    def __init__(
        self,
        buf: bytes | bytearray | memoryview | mmap.mmap,
        *,
        disassembler: Callable[[bytes, int], Iterable[Any]] | None = None,
        owned_mmap: mmap.mmap | None = None,
    ) -> None:
        self._buf = buf
        self._owned_mmap = owned_mmap
        self._disasm = disassembler if disassembler is not None else _default_disassembler()
        self.slice_offset = _find_arm64_slice_offset(buf)
        off = self.slice_offset
        if off + 32 > len(buf):
            raise ValueError("truncated 64-bit Mach-O header")
        magic, cputype, _, _, ncmds, sizeofcmds, _, _ = struct.unpack("<8I", buf[off : off + 32])
        if magic != MH_MAGIC_64_LE:
            raise ValueError(f"unsupported Mach-O magic {magic:#x}; expected 64-bit little-endian")
        if cputype != CPU_TYPE_ARM64:
            raise ValueError(f"unsupported Mach-O cputype {cputype:#x}; expected ARM64")
        if off + 32 + sizeofcmds > len(buf):
            raise ValueError("Mach-O load commands exceed buffer size")

        self.segments: list[Segment64] = []
        self.text_base: int | None = None
        # Where the functions lie. Behind them the segment has jumps into other libraries and data.
        self.code_start = 0
        self.code_end = 0
        func_starts_cmd: tuple[int, int] | None = None

        cursor = off + 32
        for _ in range(ncmds):
            if cursor + 8 > len(buf):
                raise ValueError("truncated Mach-O load command")
            cmd, cmdsize = struct.unpack("<II", buf[cursor : cursor + 8])
            if cmdsize < 8 or cursor + cmdsize > len(buf):
                raise ValueError(f"invalid Mach-O load command size {cmdsize}")
            if cmd == LC_SEGMENT_64 and cmdsize >= 56:
                segname = bytes(buf[cursor + 8 : cursor + 24]).rstrip(b"\0")
                va, vs, fo, fz = struct.unpack("<4Q", buf[cursor + 24 : cursor + 56])
                self.segments.append(Segment64(va, vs, fo, fz))
                if segname == b"__TEXT":
                    self.text_base = va
                    self.code_start, self.code_end = _code_range(buf, cursor, cmdsize) or (va, va + vs)
            elif cmd == LC_FUNCTION_STARTS and cmdsize >= 16:
                func_starts_cmd = struct.unpack("<II", buf[cursor + 8 : cursor + 16])
            cursor += cmdsize

        if self.text_base is None:
            raise ValueError("Mach-O binary missing __TEXT segment")
        if func_starts_cmd is None:
            raise ValueError("Mach-O binary missing LC_FUNCTION_STARTS")

        self.starts: list[int] = decode_function_starts(buf, off + func_starts_cmd[0], func_starts_cmd[1])
        self.starts_set: frozenset[int] = frozenset(self.starts)
        self._own_memo: dict[int, tuple[int, tuple[tuple[int, int], ...]]] = {}
        self._live_memo: dict[tuple[int, int], int] = {}

    @classmethod
    def from_path(
        cls,
        path: Path | str,
        *,
        disassembler: Callable[[bytes, int], Iterable[Any]] | None = None,
    ) -> MachOArm64:
        with open(path, "rb") as fh:
            mm = mmap.mmap(fh.fileno(), 0, access=mmap.ACCESS_READ)
        try:
            return cls(mm, disassembler=disassembler, owned_mmap=mm)
        except Exception:
            mm.close()
            raise

    @classmethod
    def from_bytes(
        cls,
        data: bytes | bytearray,
        *,
        disassembler: Callable[[bytes, int], Iterable[Any]] | None = None,
    ) -> MachOArm64:
        return cls(memoryview(data), disassembler=disassembler)

    def close(self) -> None:
        if self._owned_mmap is not None:
            self._owned_mmap.close()
            self._owned_mmap = None

    def __enter__(self) -> MachOArm64:
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def code(self, rva: int, length: int) -> bytes:
        """Read up to `length` bytes starting at `rva` (relative to `__TEXT`)."""
        if length <= 0 or rva < 0:
            return b""
        assert self.text_base is not None
        va = self.text_base + rva
        for seg in self.segments:
            if seg.vmaddr <= va < seg.vmaddr + seg.filesize:
                file_pos = self.slice_offset + seg.fileoff + (va - seg.vmaddr)
                avail = (seg.vmaddr + seg.filesize) - va
                take = min(length, avail)
                return bytes(self._buf[file_pos : file_pos + take])
        return b""

    def func_bounds(self, rva: int) -> tuple[int, int]:
        """Return `(start_rva, end_rva)` of the function containing `rva`."""
        assert self.text_base is not None
        idx = bisect.bisect_right(self.starts, rva) - 1
        if idx < 0:
            return rva, self.code_end - self.text_base
        end_rva = self.starts[idx + 1] if idx + 1 < len(self.starts) else self.code_end - self.text_base
        return self.starts[idx], end_rva

    def live_arg_regs(self, rva: int, depth: int = 0) -> int:
        """Return the bitmask of argument registers read before write starting at `rva`.

        A result belongs to its depth, further down fewer calls are followed."""
        assert self.text_base is not None
        if depth > MAX_CALL_DEPTH or not self.code_start <= self.text_base + rva < self.code_end:
            return 0
        key = (rva, depth)
        if key not in self._live_memo:
            live, calls = self._own_arg_regs(rva)
            for target, have in calls:
                live |= self.live_arg_regs(target, depth + 1) & have
            self._live_memo[key] = live
        return self._live_memo[key]

    def _own_arg_regs(self, rva: int) -> tuple[int, tuple[tuple[int, int], ...]]:
        """What the function reads itself, and its calls as `(target, registers still untouched there)`."""
        if rva in self._own_memo:
            return self._own_memo[rva]
        _, end_rva = self.func_bounds(rva)
        if end_rva - rva > MAX_FUNC_DISASM_BYTES:
            end_rva = rva + MAX_FUNC_DISASM_BYTES

        insns = list(self._disasm(self.code(rva, end_rva - rva), rva))
        count = len(insns)
        use = [0] * count
        kill = [0] * count
        succs: list[tuple[int, ...]] = [()] * count
        calls: dict[int, int] = {}

        for idx, insn in enumerate(insns):
            mn = insn.mnemonic
            regs_read, regs_write = insn.regs_access()
            read_mask = 0
            write_mask = 0
            for reg_id in regs_read:
                read_mask |= REG_BITS.get(insn.reg_name(reg_id), 0)
            for reg_id in regs_write:
                write_mask |= REG_BITS.get(insn.reg_name(reg_id), 0)

            fall = (idx + 1,) if idx + 1 < count else ()
            if mn == "bl":
                calls[idx] = insn.operands[0].imm
                succs[idx] = fall
                write_mask = CALL_CLOBBER_MASK
                read_mask = 0
            elif mn in INDIRECT_CALL_MNEMONICS:
                write_mask = CALL_CLOBBER_MASK
                succs[idx] = fall
            elif mn == "b":
                target = insn.operands[0].imm
                target_idx = (target - rva) // 4
                if 0 <= target_idx < count:
                    succs[idx] = (target_idx,)
                else:
                    calls[idx] = target
                    succs[idx] = ()
                read_mask = 0
                write_mask = 0
            elif mn.startswith("b.") or mn.startswith("bc."):
                target_idx = (insn.operands[0].imm - rva) // 4
                succs[idx] = fall + ((target_idx,) if 0 <= target_idx < count else ())
                read_mask = 0
                write_mask = 0
            elif mn in COND_REG_BRANCH_MNEMONICS:
                target_idx = (insn.operands[-1].imm - rva) // 4
                succs[idx] = fall + ((target_idx,) if 0 <= target_idx < count else ())
                write_mask = 0
            elif mn in TERMINATOR_MNEMONICS:
                succs[idx] = ()
                read_mask = 0
            else:
                # A `br` too, it is a `switch` and its first case comes next.
                succs[idx] = fall

            use[idx] = read_mask
            kill[idx] = write_mask

        # Forward dataflow: which argument registers may still hold their entry value.
        have = [0] * count
        work: list[int] = []
        if count:
            have[0] = ARG_MASK
            work.append(0)
        while work:
            idx = work.pop()
            out_mask = have[idx] & ~kill[idx]
            for nxt_idx in succs[idx]:
                if out_mask & ~have[nxt_idx]:
                    have[nxt_idx] |= out_mask
                    work.append(nxt_idx)

        live = 0
        for idx in range(count):
            live |= use[idx] & have[idx]
        passed = tuple((target, have[idx] & ARG_MASK) for idx, target in calls.items() if have[idx] & ARG_MASK)
        self._own_memo[rva] = (live & ARG_MASK, passed)
        return self._own_memo[rva]

    def arg_offsets(self, rva: int, max_bytes: int = MAX_OFFSET_SCAN_BYTES) -> dict[int, list[int]]:
        """Collect memory displacements read through `x0`-`x8` (tracking moves and stack spills)."""
        _, end_rva = self.func_bounds(rva)
        regs: dict[int, int] = {i: i for i in range(9)}
        stack: dict[tuple[str, int], int | None] = {}
        offsets: dict[int, list[int]] = {}

        for insn in self._disasm(self.code(rva, min(end_rva - rva, max_bytes)), rva):
            mn = insn.mnemonic
            _, regs_write = insn.regs_access()
            written_bits = [REG_BITS.get(insn.reg_name(reg_id), 0) for reg_id in regs_write]
            ops = insn.operands
            mem = next((op for op in ops if op.type == OP_MEM), None)
            pending: dict[int, int] = {}

            if mem is not None and mem.mem.base:
                base_name = insn.reg_name(mem.mem.base)
                if base_name in ("sp", "x29"):
                    reg_ops = [op for op in ops if op.type == OP_REG]
                    for slot_idx, reg_op in enumerate(reg_ops):
                        gpr = GPR_INDEX.get(insn.reg_name(reg_op.reg))
                        slot = (base_name, mem.mem.disp + 8 * slot_idx)
                        if mn.startswith("st"):
                            stack[slot] = regs.get(gpr) if gpr is not None else None
                        elif gpr is not None and stack.get(slot) is not None:
                            pending[gpr] = stack[slot]  # type: ignore[assignment]
                else:
                    base_gpr = GPR_INDEX.get(base_name)
                    arg_idx = regs.get(base_gpr) if base_gpr is not None else None
                    if arg_idx is not None and not mem.mem.index:
                        seen = offsets.setdefault(arg_idx, [])
                        if mem.mem.disp not in seen:
                            seen.append(mem.mem.disp)
            elif mn == "mov" and len(ops) == 2 and ops[1].type == OP_REG:
                src_gpr = GPR_INDEX.get(insn.reg_name(ops[1].reg))
                dst_gpr = GPR_INDEX.get(insn.reg_name(ops[0].reg))
                arg_idx = regs.get(src_gpr) if src_gpr is not None else None
                if arg_idx is not None and dst_gpr is not None:
                    pending[dst_gpr] = arg_idx

            if mn in ("bl", "blr"):
                regs = {k: v for k, v in regs.items() if k > 18}
            for bit in written_bits:
                for gpr in list(regs):
                    if bit == 1 << gpr:
                        del regs[gpr]
            regs.update(pending)

        return offsets


def compare_reports(
    old_bin: MachOArm64,
    old_report: dict[str, Any],
    new_bin: MachOArm64,
    new_report: dict[str, Any],
    *,
    include_offsets_for_all: bool = False,
) -> AbiComparison:
    """Compare argument-register signatures for every RVA present in both reports."""
    old_leaves = dict(extract_rva_leaves(old_report))
    new_leaves = dict(extract_rva_leaves(new_report))

    entries: list[AbiEntry] = []
    changes: list[AbiEntry] = []
    for field, old_rva in old_leaves.items():
        new_rva = new_leaves.get(field)
        if not new_rva or old_rva not in old_bin.starts_set:
            continue
        old_regs = old_bin.live_arg_regs(old_rva)
        new_regs = new_bin.live_arg_regs(new_rva)
        changed = old_regs != new_regs
        old_off = format_arg_offsets(old_bin.arg_offsets(old_rva)) if (changed or include_offsets_for_all) else ""
        new_off = format_arg_offsets(new_bin.arg_offsets(new_rva)) if (changed or include_offsets_for_all) else ""
        entry = AbiEntry(
            field=field,
            old_rva=old_rva,
            new_rva=new_rva,
            old_regs=old_regs,
            new_regs=new_regs,
            old_offsets=old_off,
            new_offsets=new_off,
        )
        entries.append(entry)
        if changed:
            changes.append(entry)

    return AbiComparison(compared=len(entries), changes=tuple(changes), all_entries=tuple(entries))


def _cmd_compare(args: argparse.Namespace) -> int:
    old_report = json.loads(args.old_report.read_text(encoding="utf-8"))
    new_report = json.loads(args.new_report.read_text(encoding="utf-8"))
    with MachOArm64.from_path(args.old_bin) as old_bin, MachOArm64.from_path(args.new_bin) as new_bin:
        result = compare_reports(
            old_bin,
            old_report,
            new_bin,
            new_report,
            include_offsets_for_all=args.all,
        )

    for entry in result.all_entries:
        if entry.changed or args.all:
            tag = "CHANGED" if entry.changed else "same   "
            old_s = format_arg_regs(entry.old_regs)
            new_s = format_arg_regs(entry.new_regs)
            print(f"{tag} {entry.field:55} {entry.old_rva:#x} {old_s:40} | {entry.new_rva:#x} {new_s}")
            if args.all:
                print(f"            old {entry.old_offsets}")
                print(f"            new {entry.new_offsets}")
    print(f"{result.compared} functions compared, {len(result.changes)} changed")

    if args.json is not None:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(json.dumps(result.to_dict(), indent=2) + "\n", encoding="utf-8")
    return 0


def _cmd_inspect(args: argparse.Namespace) -> int:
    with MachOArm64.from_path(args.binary) as binary:
        for raw_rva in args.rvas:
            rva = int(raw_rva, 16)
            regs = format_arg_regs(binary.live_arg_regs(rva))
            offs = format_arg_offsets(binary.arg_offsets(rva))
            print(f"{rva:#x} {regs} | {offs}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Compare ARM64 argument-register signatures of Discord Phoenix functions."
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_cmp = sub.add_parser("compare", help="Compare two ARM64 binaries and their ScanReport JSON files.")
    p_cmp.add_argument("old_bin", type=Path)
    p_cmp.add_argument("old_report", type=Path)
    p_cmp.add_argument("new_bin", type=Path)
    p_cmp.add_argument("new_report", type=Path)
    p_cmp.add_argument("--all", action="store_true", help="Print every compared function with dereferenced offsets")
    p_cmp.add_argument("--json", type=Path, default=None, help="Write JSON diff output to this file")

    p_ins = sub.add_parser("inspect", help="Inspect argument registers and dereferenced offsets for RVAs.")
    p_ins.add_argument("binary", type=Path)
    p_ins.add_argument("rvas", nargs="+", help="Hex RVAs, e.g. 0x1b141c")

    args = parser.parse_args(argv)
    try:
        if args.command == "compare":
            return _cmd_compare(args)
        return _cmd_inspect(args)
    except (OSError, ValueError, RuntimeError, json.JSONDecodeError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
