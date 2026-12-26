# Contributing to Phencord

Thank you for contributing to **Phencord**! To keep history, changelogs, PRs, and CI clean, this repository enforces **Conventional Commits**, **structured branch names**, **evidence-based PR descriptions**, and **in-house code reviews** locally via `.githooks` and in GitHub Actions.

## Local Setup

Enable the repository Git hooks once after cloning:

```sh
git config core.hooksPath .githooks
```

This activates:
- `commit-msg` - validates commit headers against Conventional Commits.
- `pre-push` - validates branch names before pushing.

## Branch Naming

All work branches must use lowercase `<type>/<short-kebab-description>`:

```text
<type>/<short-kebab-description>
```

Allowed prefixes: `feat/`, `fix/`, `docs/`, `style/`, `refactor/`, `perf/`, `test/`, `build/`, `ci/`, `chore/`, `revert/`, `hotfix/`, `release/`.

Examples:
- `feat/windows-pe-patcher`
- `fix/macos-gatekeeper-docs`
- `refactor/plugin-bus-dispatch`
- `docs/contributing-guide`
- `release/v0.2.0`

## Commit Messages (Conventional Commits)

Every commit message and Pull Request title must follow [Conventional Commits v1.0.0](https://www.conventionalcommits.org/):

```text
<type>(<optional-scope>): <imperative lowercase description>
<type>!: <breaking change description>
```

Allowed types:
- `feat` - new feature
- `fix` - bug fix
- `docs` - documentation only
- `style` - formatting / whitespace (no code behavior change)
- `refactor` - code restructuring without feature or bug fix
- `perf` - performance improvement
- `test` - adding or updating tests
- `build` - build system, packaging, or dependency updates
- `ci` - GitHub Actions workflows and repository automation
- `chore` - routine maintenance
- `revert` - reverting a previous commit

Suggested scopes: `sigscan`, `loader`, `hook`, `installer`, `launcher`, `updater`, `themes`, `backdrop`, `host`, `wasm-host`, `sdk`, `common`, `plugins`, `site`, `ci`, `docs`.

Examples:
- `feat(sigscan): add reversible PE32+ import table patcher for Windows`
- `fix(installer): prevent double mutation during rapid clicks`
- `build(deps): update wasmtime to resolve advisories`
- `docs: add macOS Gatekeeper quick install note`

## Pull Request Standard

Keep PRs focused on one problem and follow `.github/PULL_REQUEST_TEMPLATE.md`:

- **Problem:** Exact symptoms, root cause, or baseline numbers.
- **Change:** Concrete per-crate/per-module summary and preserved invariants.
- **Three bug questions (for bug fixes and regressions):**
  1. Why it happened.
  2. Why tests, checks, and review missed it.
  3. Where else it occurs.
- **Prevention (when applicable):** The invariant, check, or regression test that stops this bug class from returning.
- **Verification:** Concrete proof with test/check output, measured numbers, or screenshots/video for UI changes. "Tests pass" alone is not evidence.

## In-House Code Review

We do **not** run external SaaS review bots like CodeRabbit, Greptile, or cloud bot connectors on this repository. Every pull request is reviewed directly by maintainers against [REVIEW.md](./REVIEW.md):

- A structured **Code Review Summary** comment is posted directly on the PR.
- Actionable findings are posted as line-anchored inline review comments on the PR diff.
- Every `Blocker` and `Major` finding must be fixed or answered and re-verified on the latest commit before merge.

## Before Opening a Pull Request

Run formatting, file-line limits, tests, and strict lint locally:

```sh
cargo +nightly fmt --all -- --check
./scripts/check-file-lines.sh
cargo test --workspace
cargo test -p phencord-sigscan --features all-targets
cargo clippy --workspace --all-targets -- -D warnings
```

For the website and the lists of plugins no Rust is needed:

```sh
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/build_site.py --out /tmp/phencord-www
python3 -m http.server --directory /tmp/phencord-www # then open http://localhost:8000/
```
