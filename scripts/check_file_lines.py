#!/usr/bin/env python3
"""Source size limits for crates/, plugins/ and scripts/.

Only content lines count: blank lines, comments and imports are skipped.
A file may hold at most 500 lines of code and 2000 lines of tests.

Test code is a test file (tests.rs, tests_*.rs, *_tests.rs, *_test.rs, test_*.rs,
*fixture*.rs, anything under a tests/ directory, a file declared by a #[cfg(test)]
`mod x;`) and every item behind #[test] or a test-only #[cfg(...)] in other files.
"""

import os
import re
import sys

CODE_LIMIT = 500
TEST_LIMIT = 2000
ROOTS = ("crates", "plugins", "scripts")
EXTENSIONS = (".rs", ".html", ".css", ".js", ".sh", ".ps1", ".m", ".py")
SKIP_DIRS = {"target", ".git", "node_modules"}
TEST_NAME = re.compile(r"^(tests?|tests?_.+|.+_tests?|.*fixture.*)\.rs$")

RAW_STRING = re.compile(r'[bc]?r(#*)"')
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
NUMBER = re.compile(r"[0-9][0-9A-Za-z_]*")


def rust_tokens(src):
    """Tokens outside comments and whitespace as (text, first_line, last_line)."""
    tokens, i, n, line = [], 0, len(src), 1
    while i < n:
        c = src[i]
        j = i + 1
        if c.isspace():
            line += c == "\n"
            i = j
            continue
        if src.startswith("//", i):
            end = src.find("\n", i)
            i = n if end < 0 else end
            continue
        if src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            line += src.count("\n", i, j)
            i = j
            continue
        raw = RAW_STRING.match(src, i)
        ident = IDENT.match(src, i)
        if raw:
            end = src.find('"' + raw.group(1), raw.end())
            j = n if end < 0 else end + 1 + len(raw.group(1))
        elif c == '"' or (c in "bc" and src.startswith('"', i + 1)):
            j = i + (1 if c == '"' else 2)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j += 1
        elif c == "'" or (c == "b" and src.startswith("'", i + 1)):
            k = i + (1 if c == "'" else 2)
            if k < n and src[k] == "\\":
                end = src.find("'", k + 2)
                j = n if end < 0 else end + 1
            elif k + 1 < n and src[k + 1] == "'" and src[k] != "\n":
                j = k + 2
            else:
                label = IDENT.match(src, k)
                j = label.end() if label else k
        elif ident:
            j = ident.end()
        elif NUMBER.match(src, i):
            j = NUMBER.match(src, i).end()
        tokens.append((src[i:j], line, line + src.count("\n", i, j)))
        line += src.count("\n", i, j)
        i = j
    return tokens


def matching(tokens, i, open_ch, close_ch):
    """Index of the token closing the bracket opened at `i`."""
    depth = 0
    for j in range(i, len(tokens)):
        if tokens[j][0] == open_ch:
            depth += 1
        elif tokens[j][0] == close_ch:
            depth -= 1
            if depth == 0:
                return j
    return len(tokens) - 1


def is_test_attr(inner):
    """`#[test]`, `#[cfg(test)]` or `#[cfg(all(test, ...))]` from the tokens inside `[...]`."""
    joined = "".join(inner)
    return joined == "test" or joined == "cfg(test)" or joined.startswith("cfg(all(test,")


def item_end(tokens, i, semicolon_only):
    """Last token of the item whose keyword is at `i`."""
    depth = 0
    for j in range(i, len(tokens)):
        t = tokens[j][0]
        if t in ("(", "["):
            depth += 1
        elif t in (")", "]"):
            depth -= 1
        elif t == "{":
            if depth == 0 and not semicolon_only:
                return matching(tokens, j, "{", "}")
            depth += 1
        elif t == "}":
            if depth == 0:
                return j - 1
            depth -= 1
        elif t == ";" and depth == 0:
            return j
    return len(tokens) - 1


def analyze_rust(src):
    """Tokens, import flags, test flags and the test-only `mod x;` declarations."""
    tokens = rust_tokens(src)
    n = len(tokens)
    imports, tests, test_mods = [False] * n, [False] * n, []
    i = 0
    while i < n:
        prev = tokens[i - 1][0] if i else ";"
        if prev not in (";", "{", "}") and tokens[i][0] != "#":
            i += 1
            continue
        # One item: outer attributes, visibility, then its keyword.
        first, j, test_item, path_attr = i, i, False, None
        while j + 1 < n and tokens[j][0] == "#" and tokens[j + 1][0] == "[":
            close = matching(tokens, j + 1, "[", "]")
            inner = [t[0] for t in tokens[j + 2 : close]]
            test_item = test_item or is_test_attr(inner)
            if inner[:2] == ["path", "="] and len(inner) > 2:
                path_attr = inner[2].strip('"')
            j = close + 1
        if j < n and tokens[j][0] == "pub":
            j += 1
            if j < n and tokens[j][0] == "(":
                j = matching(tokens, j, "(", ")") + 1
        word = tokens[j][0] if j < n else ""
        nxt = tokens[j + 1][0] if j + 1 < n else ""
        mod_decl = word == "mod" and j + 2 < n and tokens[j + 2][0] == ";"
        if word == "use" or (word == "extern" and nxt == "crate") or mod_decl:
            end = item_end(tokens, j, True)
            for k in range(first, end + 1):
                imports[k] = True
            if mod_decl and test_item:
                test_mods.append((nxt, path_attr))
            i = end + 1
        elif test_item and j < n:
            end = item_end(tokens, j, word in ("const", "static", "type", "let"))
            for k in range(first, end + 1):
                tests[k] = True
            i = j
        else:
            i = max(j, i + 1)
    return tokens, imports, tests, test_mods


def rust_counts(src, whole_file_is_test):
    """(code lines, test lines) of a Rust file."""
    tokens, imports, tests, _ = analyze_rust(src)
    code, test = set(), set()
    for (_, first, last), imported, in_test in zip(tokens, imports, tests):
        if not imported:
            (test if in_test or whole_file_is_test else code).update(range(first, last + 1))
    return len(code), len(test - code)


# extension: (line comment prefixes, block comment (open, close), import line regex)
LINE_RULES = {
    ".js": (("//",), ("/*", "*/"), r"(import|export)\b.*\bfrom\b|import\s*['\"{*]"),
    ".css": ((), ("/*", "*/"), r"@import\b"),
    ".html": ((), ("<!--", "-->"), r"$^"),
    ".sh": (("#",), None, r"(source|\.)\s+\S"),
    ".ps1": (("#",), ("<#", "#>"), r"Import-Module\b|using\s+(module|namespace)\b|\.\s+\S"),
    ".m": (("//",), ("/*", "*/"), r"#\s*(import|include)\b|@import\b"),
    ".py": (("#",), ('"""', '"""'), r"import\s|from\s+\S+\s+import\b"),
}


def line_counts(src, ext):
    """Content lines of a non-Rust file, skipping blank, comment and import lines."""
    prefixes, block, import_re = LINE_RULES[ext]
    import_re = re.compile(import_re)
    count, in_block, open_import = 0, False, False
    for raw in src.splitlines():
        text = raw.strip()
        if in_block:
            pos = text.find(block[1])
            if pos < 0:
                continue
            in_block, text = False, text[pos + len(block[1]) :].strip()
        while block and block[0] in text:
            start = text.find(block[0])
            end = text.find(block[1], start + len(block[0]))
            if end < 0:
                in_block, text = True, text[:start].strip()
                break
            text = (text[:start] + " " + text[end + len(block[1]) :]).strip()
        if not text or (prefixes and text.startswith(prefixes)):
            continue
        if open_import:
            open_import = not (text.endswith((";", ")")) or re.search(r"\bfrom\b", text))
            continue
        if import_re.match(text):
            unfinished = "{" in text and "}" not in text if ext == ".js" else "(" in text
            open_import = unfinished and ")" not in text
            continue
        count += 1
    return count


def source_files(root):
    for top in ROOTS:
        for dirpath, dirnames, filenames in os.walk(os.path.join(root, top)):
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
            for name in sorted(filenames):
                if name.endswith(EXTENSIONS):
                    yield os.path.join(dirpath, name)


def declared_path(owner, name, path_attr):
    """File a `mod name;` declared in `owner` points at."""
    folder = os.path.dirname(owner)
    if path_attr:
        return os.path.normpath(os.path.join(folder, path_attr))
    stem = os.path.splitext(os.path.basename(owner))[0]
    if stem not in ("mod", "lib", "main"):
        folder = os.path.join(folder, stem)
    flat = os.path.join(folder, name + ".rs")
    return flat if os.path.exists(flat) else os.path.join(folder, name, "mod.rs")


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    files = list(source_files(root))
    sources, declared_tests = {}, set()
    for path in files:
        with open(path, encoding="utf-8") as f:
            sources[path] = f.read()
        if path.endswith(".rs"):
            for name, path_attr in analyze_rust(sources[path])[3]:
                declared_tests.add(declared_path(path, name, path_attr))

    violations = []
    for path in files:
        rel = os.path.relpath(path, root)
        if path.endswith(".rs"):
            test_file = (
                TEST_NAME.match(os.path.basename(path)) is not None
                or "tests" in rel.split(os.sep)[:-1]
                or path in declared_tests
            )
            code, test = rust_counts(sources[path], test_file)
        else:
            code, test = line_counts(sources[path], os.path.splitext(path)[1]), 0
        if code > CODE_LIMIT:
            violations.append((code, f"{code} code lines (limit {CODE_LIMIT}): {rel}"))
        if test > TEST_LIMIT:
            violations.append((test, f"{test} test lines (limit {TEST_LIMIT}): {rel}"))

    if violations:
        for _, message in sorted(violations, reverse=True):
            print(message)
        print(f"FAIL: {len(violations)} limit violation(s) in {len(files)} source file(s).")
        print("Split oversized files into cohesive submodules and re-run ./scripts/check-file-lines.sh.")
        return 1
    print(
        f"PASS: all {len(files)} source file(s) are within {CODE_LIMIT} code and {TEST_LIMIT} test "
        "lines (blank lines, comments and imports are not counted)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
