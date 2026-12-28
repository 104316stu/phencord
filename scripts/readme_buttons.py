"""The download buttons of README.md are pictures, and nothing puts the size of a new release into them."""

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The buttons and the files they lead to.
BUTTONS = {
    "docs/media/get-windows.svg": "PhencordInstaller-windows-x86_64.exe",
    "docs/media/get-macos.svg": "PhencordInstaller-macos-universal.dmg",
    "docs/media/get-linux.svg": "PhencordInstaller-linux-x86_64",
}
SIZE = re.compile(r"(\d+) MB")


def stale(release):
    """The buttons that are off by more than a tenth from the files of `release`, and what is wrong with each."""
    out = {}
    for name, file in BUTTONS.items():
        size, said = release.size(file), int(SIZE.search((ROOT / name).read_text(encoding="utf-8"))[1])
        if abs(said - size) * 10 > size:
            out[name] = f"The button in README.md says {said} MB, {file} has {size} MB"
    return out
