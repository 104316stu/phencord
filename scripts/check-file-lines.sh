#!/usr/bin/env bash
# Enforces the source size limits: <= 500 code lines and <= 2000 test lines per file,
# not counting blank lines, comments, or imports (see check_file_lines.py).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec python3 -B "$SCRIPT_DIR/check_file_lines.py" "$@"
