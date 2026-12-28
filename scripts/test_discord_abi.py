#!/usr/bin/env python3
"""Unit tests for `scripts/discord_abi.py` (Mach-O parsing, CFG dataflow, and ARM64 decoding)."""

from __future__ import annotations

import contextlib
import io
import json
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))
import discord_abi  # noqa: E402

# Minimal real ARM64 instruction encodings (little-endian 32-bit words).
INSN_RET = 0xD65F03C0
INSN_MOV_X0_0 = 0xD2800000  # movz x0, #0
INSN_MOV_X1_0 = 0xD2800001  # movz x1, #0
INSN_MOV_X19_X0 = 0xAA0003F3  # orr x19, xzr, x0  (disassembles as `mov x19, x0`)
INSN_ADD_X0_X0_X1 = 0x8B010000  # add x0, x0, x1
INSN_ADD_X0_X0_X2 = 0x8B020000  # add x0, x0, x2
INSN_ADD_X0_X1_X2 = 0x8B020020  # add x0, x1, x2
INSN_ADD_X0_X0_X8 = 0x8B080000  # add x0, x0, x8
INSN_FADD_D0_D0_D1 = 0x1E612800  # fadd d0, d0, d1
INSN_LDR_X0_X0_10 = 0xF9400800  # ldr x0, [x0, #0x10]
INSN_LDR_X9_X19_48 = 0xF9402669  # ldr x9, [x19, #0x48]
INSN_STR_X0_SP_10 = 0xF9000BE0  # str x0, [sp, #0x10]
INSN_LDR_X10_SP_10 = 0xF9400BEA  # ldr x10, [sp, #0x10]
INSN_LDR_X0_X10_20 = 0xF9401140  # ldr x0, [x10, #0x20]
INSN_CBZ_X2_PLUS8 = 0xB4000042  # cbz x2, .+8
INSN_BLR_X3 = 0xD63F0060  # blr x3


def insn_bl(byte_delta: int) -> int:
    return 0x94000000 | ((byte_delta // 4) & 0x03FFFFFF)


def insn_b(byte_delta: int) -> int:
    return 0x14000000 | ((byte_delta // 4) & 0x03FFFFFF)


def encode_uleb128(value: int) -> bytes:
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def build_synthetic_macho(
    funcs: list[tuple[int, list[int]]],
    *,
    fat: bool = False,
    text_base: int = 0x100000000,
    code_end: int | None = None,
) -> bytes:
    """Build a valid minimal ARM64 Mach-O (thin or universal) containing `funcs`.

    With `code_end` the segment names its section `__text`, which ends there."""
    code_offset = 0x1000
    max_end = max(rva + len(words) * 4 for rva, words in funcs)
    fs_offset = (max(code_offset, max_end) + 0xFF) & ~0xFF

    fs_bytes = bytearray()
    prev = 0
    for rva, _ in sorted(funcs):
        assert rva >= prev
        fs_bytes.extend(encode_uleb128(rva - prev))
        prev = rva
    fs_bytes.append(0)

    total_size = fs_offset + len(fs_bytes)
    buf = bytearray(total_size)

    for rva, words in funcs:
        for idx, word in enumerate(words):
            struct.pack_into("<I", buf, rva + idx * 4, word)
    buf[fs_offset : fs_offset + len(fs_bytes)] = fs_bytes

    sections = b""
    if code_end is not None:
        for name, start, end in ((b"__text", code_offset, code_end), (b"__stubs", code_end, fs_offset)):
            sections += struct.pack(
                "<16s16s2Q8I",
                name.ljust(16, b"\0"),
                b"__TEXT".ljust(16, b"\0"),
                text_base + start,
                end - start,
                start,
                *(0,) * 7,
            )

    # Two load commands: LC_SEGMENT_64 (72 bytes and its sections) + LC_FUNCTION_STARTS (16 bytes).
    seg_cmd = struct.pack(
        "<II16s4Q4I",
        discord_abi.LC_SEGMENT_64,
        72 + len(sections),
        b"__TEXT".ljust(16, b"\0"),
        text_base,
        total_size,
        0,
        total_size,
        5,
        5,
        len(sections) // 80,
        0,
    ) + sections
    fs_cmd = struct.pack("<IIII", discord_abi.LC_FUNCTION_STARTS, 16, fs_offset, len(fs_bytes))
    load_cmds = seg_cmd + fs_cmd

    header = struct.pack(
        "<8I",
        discord_abi.MH_MAGIC_64_LE,
        discord_abi.CPU_TYPE_ARM64,
        0,
        2,  # MH_EXECUTE
        2,  # ncmds
        len(load_cmds),
        0,
        0,
    )
    buf[0:32] = header
    buf[32 : 32 + len(load_cmds)] = load_cmds
    thin = bytes(buf)

    if not fat:
        return thin

    # Wrap inside a universal Mach-O with a dummy x86_64 slice followed by the arm64 slice.
    slice_offset = 0x1000
    fat_buf = bytearray(slice_offset + len(thin))
    fat_buf[0:8] = struct.pack(">4sI", discord_abi.FAT_MAGIC_BE, 2)
    # Dummy x86_64 slice (CPU_TYPE_X86_64 = 0x01000007)
    fat_buf[8:28] = struct.pack(">5I", 0x01000007, 3, 0x800, 16, 12)
    # Real ARM64 slice
    fat_buf[28:48] = struct.pack(">5I", discord_abi.CPU_TYPE_ARM64, 0, slice_offset, len(thin), 12)
    fat_buf[slice_offset : slice_offset + len(thin)] = thin
    return bytes(fat_buf)


class FakeInsn:
    """Minimal duck-typed instruction object for pure-Python CFG tests (no Capstone needed)."""

    _REG_IDS = {
        **{f"x{i}": i + 1 for i in range(31)},
        **{f"w{i}": 40 + i for i in range(31)},
        **{f"d{i}": 80 + i for i in range(32)},
        "sp": 200,
    }
    _ID_TO_NAME = {v: k for k, v in _REG_IDS.items()}

    def __init__(
        self,
        mnemonic: str,
        *,
        reads: tuple[str, ...] = (),
        writes: tuple[str, ...] = (),
        imm: int | None = None,
        mem: tuple[str, int, int] | None = None,
        reg_ops: tuple[str, ...] = (),
    ) -> None:
        self.mnemonic = mnemonic
        self._reads = [self._REG_IDS[r] for r in reads]
        self._writes = [self._REG_IDS[w] for w in writes]
        ops = []
        for r in reg_ops:
            ops.append(SimpleNamespace(type=discord_abi.OP_REG, reg=self._REG_IDS[r], imm=0))
        if mem is not None:
            base, disp, index = mem
            ops.append(
                SimpleNamespace(
                    type=discord_abi.OP_MEM,
                    mem=SimpleNamespace(base=self._REG_IDS[base], disp=disp, index=index),
                    imm=0,
                )
            )
        if imm is not None:
            ops.append(SimpleNamespace(type=2, imm=imm))
        self.operands = ops

    def regs_access(self) -> tuple[list[int], list[int]]:
        return self._reads, self._writes

    def reg_name(self, reg_id: int) -> str:
        return self._ID_TO_NAME[reg_id]


class TestDiscordAbiPurePython(unittest.TestCase):
    """Tests that always run under plain python3 without Capstone installed."""

    def test_extract_rva_leaves_unwraps_ok_and_filters_non_rvas(self) -> None:
        report = {
            "schema_version": 55,
            "gpui": {
                "Ok": {
                    "div_child_button_rva": 0x1000,
                    "switch_desc_off": 0x20,
                    "flag_rva": True,
                }
            },
            "settings": {"Err": "not found"},
            "menus": {
                "Ok": {
                    "items_rvas": [0x2000, 0x2040],
                    "count": 2,
                }
            },
        }
        leaves = dict(discord_abi.extract_rva_leaves(report))
        self.assertEqual(
            leaves,
            {
                "gpui.div_child_button_rva": 0x1000,
                "menus.items_rvas[0]": 0x2000,
                "menus.items_rvas[1]": 0x2040,
            },
        )

    def test_macho_parsing_thin_and_fat_and_uleb128(self) -> None:
        funcs = [
            (0x1000, [INSN_ADD_X0_X0_X1, INSN_RET]),
            (0x1200, [INSN_MOV_X0_0, INSN_RET]),
        ]
        noop_disasm = lambda _code, _rva: []  # noqa: E731
        for fat in (False, True):
            raw = build_synthetic_macho(funcs, fat=fat)
            binary = discord_abi.MachOArm64.from_bytes(raw, disassembler=noop_disasm)
            self.assertEqual(binary.starts, [0x1000, 0x1200])
            self.assertEqual(binary.func_bounds(0x1000), (0x1000, 0x1200))
            self.assertEqual(binary.code(0x1000, 8), struct.pack("<2I", INSN_ADD_X0_X0_X1, INSN_RET))

    def test_macho_rejects_non_arm64_and_truncated_input(self) -> None:
        noop_disasm = lambda _code, _rva: []  # noqa: E731
        with self.assertRaises(ValueError):
            discord_abi.MachOArm64.from_bytes(b"short", disassembler=noop_disasm)
        bad_cpu = bytearray(build_synthetic_macho([(0x1000, [INSN_RET])]))
        struct.pack_into("<I", bad_cpu, 4, 0x01000007)  # x86_64
        with self.assertRaises(ValueError):
            discord_abi.MachOArm64.from_bytes(bytes(bad_cpu), disassembler=noop_disasm)

    def test_dataflow_kills_overwritten_reg_and_propagates_through_calls_and_tail_calls(self) -> None:
        # 0x1000: clobbers x1 before calling 0x1040 (which reads x0, x1, x2) -> caller reads x0, x2 only.
        # 0x1040: adds x0, x1, x2; tail-calls 0x1080 (which reads x8).
        # 0x1080: reads x8 and returns.
        program = {
            0x1000: [
                FakeInsn("mov", writes=("x1",)),
                FakeInsn("bl", imm=0x1040),
                FakeInsn("ret"),
            ],
            0x1040: [
                FakeInsn("add", reads=("x0", "x1"), writes=("x0",)),
                FakeInsn("add", reads=("x0", "x2"), writes=("x0",)),
                FakeInsn("b", imm=0x1080),
            ],
            0x1080: [
                FakeInsn("add", reads=("x8",), writes=("x0",)),
                FakeInsn("ret"),
            ],
        }
        raw = build_synthetic_macho([(0x1000, [0, 0, 0]), (0x1040, [0, 0, 0]), (0x1080, [0, 0])])
        binary = discord_abi.MachOArm64.from_bytes(raw, disassembler=lambda _code, rva: program[rva])
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1080)), "x8")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1040)), "x0 x1 x2 x8")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1000)), "x0 x2 x8")

    def test_dataflow_branch_and_recursion_and_indirect_call(self) -> None:
        # 0x1000: cbz x2 -> skip mov x1; self-recursive bl 0x1000; blr x3 (reads x3, clobbers x0..x18);
        #         after blr, reading x4 must NOT count because x4 was clobbered by blr!
        program = {
            0x1000: [
                FakeInsn("cbz", reads=("x2",), imm=0x1008),
                FakeInsn("mov", writes=("x1",)),
                FakeInsn("add", reads=("x1",), writes=("x0",)),  # x1 is still live on the cbz-taken path!
                FakeInsn("bl", imm=0x1000),  # recursion terminates cleanly
                FakeInsn("blr", reads=("x3",)),  # clobbers x0..x18
                FakeInsn("add", reads=("x4",), writes=("x0",)),  # x4 already clobbered by blr
                FakeInsn("ret"),
            ],
        }
        raw = build_synthetic_macho([(0x1000, [0] * 7)])
        binary = discord_abi.MachOArm64.from_bytes(raw, disassembler=lambda _code, rva: program[rva])
        # Note: bl 0x1000 clobbers x3 before blr x3? Yes! Let's verify x1 and x2 are live, x3/x4 clobbered by bl.
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1000)), "x1 x2")

    def test_a_call_into_another_library_reads_nothing(self) -> None:
        # The jump at 0x1010 lies behind `__text`, what comes after it is not code of Discord.
        program = {0x1000: [FakeInsn("add", reads=("x0",), writes=("x9",)), FakeInsn("bl", imm=0x1010), FakeInsn("ret")]}
        raw = build_synthetic_macho([(0x1000, [0, 0, 0])], code_end=0x1010)
        binary = discord_abi.MachOArm64.from_bytes(raw, disassembler=lambda _code, rva: program[rva])
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1000)), "x0")
        self.assertEqual(binary.func_bounds(0x1000), (0x1000, 0x1010))

    def test_a_result_does_not_depend_on_what_was_asked_before(self) -> None:
        # A chain longer than the calls that are followed, its last function reads x7.
        # 0x2000 and 0x2040 call each other, one reads x1 and the other x2.
        last = 0x1000 + 0x40 * (discord_abi.MAX_CALL_DEPTH + 1)
        program = {rva: [FakeInsn("b", imm=rva + 0x40)] for rva in range(0x1000, last, 0x40)}
        program[last] = [FakeInsn("add", reads=("x7",), writes=("x0",)), FakeInsn("ret")]
        program[0x2000] = [FakeInsn("add", reads=("x1",), writes=("x9",)), FakeInsn("b", imm=0x2040)]
        program[0x2040] = [FakeInsn("add", reads=("x2",), writes=("x9",)), FakeInsn("b", imm=0x2000)]
        raw = build_synthetic_macho([(rva, [0] * len(insns)) for rva, insns in program.items()])

        def fresh() -> discord_abi.MachOArm64:
            return discord_abi.MachOArm64.from_bytes(raw, disassembler=lambda _code, rva: program[rva])

        alone = {rva: discord_abi.format_arg_regs(fresh().live_arg_regs(rva)) for rva in program}
        self.assertEqual((alone[0x1000], alone[0x1040]), ("nothing", "x7"))
        self.assertEqual((alone[0x2000], alone[0x2040]), ("x1 x2", "x1 x2"))
        for order in (sorted(program), sorted(program, reverse=True)):
            binary = fresh()
            self.assertEqual({rva: discord_abi.format_arg_regs(binary.live_arg_regs(rva)) for rva in order}, alone)

    def test_the_first_case_of_a_switch_belongs_to_the_function(self) -> None:
        program = {
            0x1000: [
                FakeInsn("add", reads=("x0",), writes=("x9",)),
                FakeInsn("br", reads=("x9",)),
                FakeInsn("str", reads=("x8",)),
                FakeInsn("ret"),
            ]
        }
        raw = build_synthetic_macho([(0x1000, [0] * 4)])
        binary = discord_abi.MachOArm64.from_bytes(raw, disassembler=lambda _code, rva: program[rva])
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1000)), "x0 x8")

    def test_compare_reports_detects_added_parameter(self) -> None:
        old_prog = {0x1000: [FakeInsn("add", reads=("x0", "x1"), writes=("x0",)), FakeInsn("ret")]}
        new_prog = {
            0x1020: [
                FakeInsn("add", reads=("x0", "x1"), writes=("x0",)),
                FakeInsn("add", reads=("x0", "x2"), writes=("x0",)),
                FakeInsn("ret"),
            ]
        }
        old_bin = discord_abi.MachOArm64.from_bytes(
            build_synthetic_macho([(0x1000, [0, 0])]),
            disassembler=lambda _c, rva: old_prog[rva],
        )
        new_bin = discord_abi.MachOArm64.from_bytes(
            build_synthetic_macho([(0x1020, [0, 0, 0])]),
            disassembler=lambda _c, rva: new_prog[rva],
        )
        old_rep = {"settings": {"Ok": {"sidebar_rva": 0x1000}}}
        new_rep = {"settings": {"Ok": {"sidebar_rva": 0x1020}}}
        diff = discord_abi.compare_reports(old_bin, old_rep, new_bin, new_rep)
        self.assertEqual(diff.compared, 1)
        self.assertEqual(len(diff.changes), 1)
        change = diff.changes[0]
        self.assertEqual(change.field, "settings.sidebar_rva")
        self.assertEqual(discord_abi.format_arg_regs(change.old_regs), "x0 x1")
        self.assertEqual(discord_abi.format_arg_regs(change.new_regs), "x0 x1 x2")


@unittest.skipUnless(discord_abi.HAS_CAPSTONE, "capstone not installed in this Python interpreter")
class TestDiscordAbiCapstone(unittest.TestCase):
    """End-to-end tests with real ARM64 machine code disassembled by Capstone."""

    def test_real_arm64_register_liveness_and_call_propagation(self) -> None:
        # 0x1000: add x0, x0, x1; bl 0x1020; ret  -> reads x0, x1, x8 (x8 comes from 0x1020)
        # 0x1020: add x0, x0, x8; ret             -> reads x0, x8
        # 0x1040: mov x1, #0; add x0, x0, x1; ret -> reads x0 only (x1 killed first)
        # 0x1060: fadd d0, d0, d1; ret            -> reads v0, v1
        # 0x1080: b 0x1020                        -> tail-calls 0x1020 -> reads x0, x8
        # 0x10A0: cbz x2, .+8; mov x1, #0; add x0, x1, x2; ret -> reads x1, x2 (x1 live on taken branch)
        # 0x10C0: blr x3; ret                     -> reads x3
        funcs = [
            (0x1000, [INSN_ADD_X0_X0_X1, insn_bl(0x20 - 4), INSN_RET]),
            (0x1020, [INSN_ADD_X0_X0_X8, INSN_RET]),
            (0x1040, [INSN_MOV_X1_0, INSN_ADD_X0_X0_X1, INSN_RET]),
            (0x1060, [INSN_FADD_D0_D0_D1, INSN_RET]),
            (0x1080, [insn_b(0x1020 - 0x1080)]),
            (0x10A0, [INSN_CBZ_X2_PLUS8, INSN_MOV_X1_0, INSN_ADD_X0_X1_X2, INSN_RET]),
            (0x10C0, [INSN_BLR_X3, INSN_RET]),
        ]
        raw = build_synthetic_macho(funcs, fat=True)
        binary = discord_abi.MachOArm64.from_bytes(raw)
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1000)), "x0 x1 x8")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1020)), "x0 x8")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1040)), "x0")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1060)), "v0 v1")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x1080)), "x0 x8")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x10A0)), "x1 x2")
        self.assertEqual(discord_abi.format_arg_regs(binary.live_arg_regs(0x10C0)), "x3")

    def test_real_arm64_arg_offsets_tracks_moves_and_stack_spills(self) -> None:
        # 0x1000: mov x19, x0; str x0, [sp, #0x10]; ldr x0, [x0, #0x10];
        #         ldr x9, [x19, #0x48]; ldr x10, [sp, #0x10]; ldr x0, [x10, #0x20]; ret
        # Tracks dereferences of original x0 across direct use, register copy x19, and sp spill.
        funcs = [
            (
                0x1000,
                [
                    INSN_MOV_X19_X0,
                    INSN_STR_X0_SP_10,
                    INSN_LDR_X0_X0_10,
                    INSN_LDR_X9_X19_48,
                    INSN_LDR_X10_SP_10,
                    INSN_LDR_X0_X10_20,
                    INSN_RET,
                ],
            ),
        ]
        binary = discord_abi.MachOArm64.from_bytes(build_synthetic_macho(funcs))
        offs = binary.arg_offsets(0x1000)
        self.assertEqual(offs, {0: [0x10, 0x48, 0x20]})
        self.assertEqual(discord_abi.format_arg_offsets(offs), "x0[10 48 20]")

    def test_cli_compare_writes_json_and_reports_added_arg(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            old_bin = root / "old.bin"
            new_bin = root / "new.bin"
            old_rep = root / "old.json"
            new_rep = root / "new.json"
            out_json = root / "diff.json"

            old_bin.write_bytes(
                build_synthetic_macho(
                    [
                        (0x1000, [INSN_ADD_X0_X0_X1, INSN_RET]),
                        (0x1020, [INSN_MOV_X0_0, INSN_RET]),
                    ]
                )
            )
            new_bin.write_bytes(
                build_synthetic_macho(
                    [
                        (0x1000, [INSN_ADD_X0_X0_X1, INSN_ADD_X0_X0_X2, INSN_RET]),
                        (0x1020, [INSN_MOV_X0_0, INSN_RET]),
                    ]
                )
            )
            rep = {
                "settings": {"Ok": {"sidebar_rva": 0x1000}},
                "gpui": {"Ok": {"unchanged_rva": 0x1020}},
            }
            old_rep.write_text(json.dumps(rep), encoding="utf-8")
            new_rep.write_text(json.dumps(rep), encoding="utf-8")

            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout):
                rc = discord_abi.main(
                    ["compare", str(old_bin), str(old_rep), str(new_bin), str(new_rep), "--json", str(out_json)]
                )
            self.assertEqual(rc, 0)
            self.assertIn("CHANGED settings.sidebar_rva", stdout.getvalue())
            self.assertIn("2 functions compared, 1 changed", stdout.getvalue())
            payload = json.loads(out_json.read_text(encoding="utf-8"))
            self.assertEqual(payload["compared"], 2)
            self.assertEqual(payload["changed_count"], 1)
            self.assertEqual(payload["changes"][0]["old_regs"], "x0 x1")
            self.assertEqual(payload["changes"][0]["new_regs"], "x0 x1 x2")


if __name__ == "__main__":
    unittest.main()
