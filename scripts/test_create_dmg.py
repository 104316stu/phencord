import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "create-dmg.sh"
# What the script calls, without a disk image. `convert` finds the image busy as often as the file `busy` says.
TOOLS = {
    "hdiutil": """
        echo "$1" >> "$FAKE/calls"
        for last in "$@"; do :; done
        case "$1" in
          create) : > "$last" ;;
          attach) mkdir -p "$FAKE/Volumes/image"; printf '/dev/disk9\\tApple_HFS\\t%s\\n' "$FAKE/Volumes/image" ;;
          detach) rm -rf "$FAKE/Volumes/image" ;;
          convert)
            if [ "$(grep -c convert "$FAKE/calls")" -le "$(cat "$FAKE/busy")" ]; then
              echo "hdiutil: convert failed - Resource temporarily unavailable" >&2
              exit 1
            fi
            echo image > "$last" ;;
        esac""",
    "ditto": 'cp -R "$1" "$2"',
    "osascript": "cat >/dev/null",
    "sleep": 'echo "sleep $1" >> "$FAKE/calls"',
}


@unittest.skipIf(os.name == "nt", "create-dmg.sh is for macOS")
class CreateDmgTests(unittest.TestCase):
    def pack(self, busy):
        """Runs the script and says how it ended, what it printed as an error, the calls and the file it made."""
        with tempfile.TemporaryDirectory() as folder:
            fake = Path(folder)
            (fake / "busy").write_text(str(busy))
            (fake / "bin").mkdir()
            for name, body in TOOLS.items():
                tool = fake / "bin" / name
                tool.write_text(f"#!/bin/sh\n{body}\n")
                tool.chmod(0o755)
            (fake / "Phencord.app").mkdir()
            out = fake / "dist" / "Phencord.dmg"
            env = os.environ | {"FAKE": folder, "PATH": f"{fake / 'bin'}{os.pathsep}{os.environ['PATH']}"}
            done = subprocess.run(["sh", str(SCRIPT), str(fake / "Phencord.app"), str(out)], env=env, capture_output=True, text=True, timeout=60)
            calls = (fake / "calls").read_text().split("\n")
            return done.returncode, done.stderr, calls, out.read_text() if out.exists() else None

    def test_an_image_that_is_busy_for_a_moment_is_packed_later(self):
        for busy in (0, 1, 5):
            code, _, calls, made = self.pack(busy)
            self.assertEqual((code, made), (0, "image\n"), f"busy {busy} times")
            self.assertEqual(calls.count("convert"), busy + 1)
            self.assertEqual(calls.count("sleep 5"), busy)

    def test_an_image_that_stays_busy_ends_the_build_with_its_error(self):
        code, error, calls, made = self.pack(100)
        self.assertEqual((code, made), (1, None))
        self.assertEqual(calls.count("convert"), 6)
        self.assertIn("Resource temporarily unavailable", error)


if __name__ == "__main__":
    unittest.main()
