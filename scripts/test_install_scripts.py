import hashlib
import os
import re
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
ASSET = "phencord-linux-x86_64.tar.gz"

# Stand in for the programs install.sh asks. curl finds the files in $RELEASE.
UNAME = '[ "$1" = -s ] && echo Linux || echo x86_64'
CURL = """
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift ;;
    https://*) url="$1" ;;
  esac
  shift
done
cp "$RELEASE/${url##*/}" "$out"
"""
# What the window does. The last two end like a program without its library and like one without a graphics driver.
STAYS_OPEN = "exec /bin/sleep 5"
CLOSED_AT_ONCE = "exit 0"
LIBRARY_MISSING = "exit 127"
NO_DRIVER = "exit 1"


def program(path, text):
    path.write_text(f"#!/bin/sh\n{text}\n", encoding="utf-8")
    path.chmod(0o755)


@unittest.skipIf(os.name == "nt", "install.sh is for macOS and Linux")
class InstallShTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        self.home = root / "home of ann"
        self.bin = root / "bin"
        self.release = root / "release"
        for made in (self.home, self.bin, self.release):
            made.mkdir()

        program(root / "phencord", 'echo "$@" >> "$HOME/called"')
        program(root / "phencord-installer", 'touch "$HOME/window"; . "$HOME/ends"')
        (root / "libphencord.so").write_bytes(b"")
        with tarfile.open(self.release / ASSET, "w:gz") as archive:
            for name in ("phencord", "phencord-installer", "libphencord.so"):
                archive.add(root / name, name)
        digest = hashlib.sha256((self.release / ASSET).read_bytes()).hexdigest()
        (self.release / "checksums.sha256").write_text(f"{digest}  {ASSET}\n", encoding="utf-8")

        program(self.bin / "uname", UNAME)
        program(self.bin / "curl", CURL)
        program(self.bin / "sleep", "exec /bin/sleep 1")
        self.env = {
            "PATH": f"{self.bin}:/usr/bin:/bin",
            "HOME": str(self.home),
            "TMPDIR": str(root),
            "RELEASE": str(self.release),
            "DISPLAY": ":0",
        }

    def install(self, window):
        (self.home / "ends").write_text(window, encoding="utf-8")
        done = subprocess.run(
            ["/bin/sh", str(SCRIPTS / "install.sh")], env=self.env, capture_output=True, text=True, timeout=60
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout

    def called(self):
        return (self.home / "called").read_text(encoding="utf-8").split()

    def test_the_window_opens_where_it_can(self):
        for window in (STAYS_OPEN, CLOSED_AT_ONCE):
            with self.subTest(window=window):
                said = self.install(window)
                self.assertIn("Opening Phencord Installer", said)
                self.assertNotIn("run these three commands", said)
                self.assertTrue((self.home / "window").exists())
                (self.home / "window").unlink()

    def test_without_the_window_there_are_commands_that_work(self):
        no_desktop = {name: value for name, value in self.env.items() if name != "DISPLAY"}
        for window, env in ((LIBRARY_MISSING, self.env), (NO_DRIVER, self.env), (STAYS_OPEN, no_desktop)):
            with self.subTest(window=window, desktop="DISPLAY" in env):
                self.env = env
                (self.home / "called").unlink(missing_ok=True)
                said = self.install(window)
                self.assertEqual(self.called(), ["init"])
                commands = [line for line in said.splitlines() if line.startswith("  ")]
                for command in commands:
                    subprocess.run(["/bin/sh", "-c", command], env=self.env, check=True, timeout=60)
                self.assertEqual(self.called(), ["init", "download-phoenix", "install", "run"])
                self.assertEqual("cannot be shown" in said, "DISPLAY" in env)


class InstallPs1Tests(unittest.TestCase):
    def test_the_window_needs_somebody_who_sees_it(self):
        text = (SCRIPTS / "install.ps1").read_text(encoding="utf-8")
        before = text[: text.index("Start-Process -FilePath $Installer")].splitlines()
        condition = [line.strip() for line in before if line.strip().startswith("if (")][-1]
        for part in ('$env:PHENCORD_NO_OPEN -ne "1"', "[Environment]::UserInteractive", "Test-Path $Installer"):
            self.assertIn(part, condition)

    def test_without_the_window_there_are_commands(self):
        """There is no PowerShell to run it here, so this reads the lines in their order."""
        text = (SCRIPTS / "install.ps1").read_text(encoding="utf-8")
        part = text[text.index("$Installer = Join-Path") : text.index("} finally {")]
        code = "\n".join(line for line in part.splitlines() if not line.strip().startswith("#"))
        steps = (
            r"\$Opened = \$false\n",
            r"if \(\$env:PHENCORD_NO_OPEN .*\{\n",
            # An error of Start-Process would end the whole script.
            r"try \{\n",
            r"\$Window = Start-Process -FilePath \$Installer -PassThru\n",
            r"\$null = \$Window\.Handle\n",
            # A window that is open already ends the second one with 0, and a lost exit code is no failure either.
            r"\$Opened = -not \(\$Window\.WaitForExit\(3000\) -and \$Window\.ExitCode\)\n",
            r"\} catch \{\n",
            r"if \(-not \$Opened\) \{ Write-Host \"The window cannot be shown on this computer\.\" \}\n",
            r"    \}\n    if \(-not \$Opened\) \{\n",
            r"phencord\.exe`\" download-phoenix",
            r"phencord\.exe`\" install",
        )
        self.assertRegex(code, re.compile(".*".join(steps), re.DOTALL))
        self.assertEqual(code.count("$Opened = "), 2)
        self.assertNotIn(" -Wait", code)


if __name__ == "__main__":
    unittest.main()
