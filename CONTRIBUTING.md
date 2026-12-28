# Contributing to Phencord

Thank you for contributing to **Phencord**! To keep history, changelogs, PRs, and CI clean, this repository enforces **Conventional Commits**, **structured branch names**, **evidence-based PR descriptions**, and **in-house code reviews** locally via `.githooks` and in GitHub Actions.

## How a Pull Request Goes

1. **Ask first if it is more than a fix.** Before you build a new plugin or change how something works, write a post in [Ideas](https://github.com/aerosstube/phencord/discussions/categories/ideas), so that nobody works for nothing. A fix can come right away.
2. **Open it against `main`.** There is no development branch. The Nightly is built from `main` every night and releases are made from it too, so only finished work goes in.
3. **Solve one problem.** A second fix or a cleanup gets a pull request of its own.
4. **Run the [checks](#before-opening-a-pull-request) yourself.** For a pull request from a fork, GitHub starts them only after one of us has looked at the code, and asks us again after every push.
5. **Answer the review.** We comment on the lines in question. Fix what we found, or say why it is right as it is.
6. **We merge it.** A pull request from a fork goes in as one commit with your name and the title of the pull request, because the list of changes in a release is made of these titles. So from a fork only the title has to follow the rules below. Your branch and your commits may be called anything.

Please leave the version number alone. It changes with the release.

## Labels

A workflow sets them and keeps them right. You do not need to do anything.

| Label | What it says |
|---|---|
| `ready` | It is our turn. Nothing is missing from you. |
| `needs work` | It is your turn. One of our comments is open, a check failed, the title does not follow the rules, or the description says nothing under Problem, Change or Verification. |
| `needs rebase` | It is your turn. The pull request conflicts with `main`. |
| `on hold` | We are not merging it yet, and a comment says why. |
| `enhancement`, `bug`, `performance`, `documentation`, `maintenance` | What it is. This comes from the title. |
| `plugins`, `core`, `sdk`, `themes`, `installer`, `website`, `ci` | What it touches. This comes from the files. `core` runs inside Discord, so we look at it twice. |
| `community` | It comes from somebody outside the project. |

## What a Plugin Needs

- **Off means off.** A plugin that is off attaches no hook and does no work.
- **No addresses in the code.** Discord Stable changes at least every two weeks, and then everything in it is somewhere else. Places in Discord come from the scanner in `crates/phencord-sigscan`.
- **Quiet where it cannot work.** Say in [docs/PLUGINS.md](docs/PLUGINS.md) on which systems it works. On the others it does nothing and reports no failure.
- **Proof.** Tests for its behavior, and a screenshot or a video of it in Discord Stable.

## Local Setup

Enable the repository Git hooks once after cloning. In a fork you can leave them off.

```sh
git config core.hooksPath .githooks
```

This activates:
- `commit-msg` - validates commit headers against Conventional Commits.
- `pre-push` - validates branch names before pushing.

## Branch Naming

All branches in this repository must use lowercase `<type>/<short-kebab-description>`:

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

Every Pull Request title, and every commit message in this repository, must follow [Conventional Commits v1.0.0](https://www.conventionalcommits.org/):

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
- **Verification:** Concrete proof with test/check output, measured numbers, or screenshots/video for UI changes, and the system and the version of Discord you tried it on. "Tests pass" alone is not evidence.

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

For the website and the plugin list, no Rust is needed:

```sh
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/build_site.py --out /tmp/phencord-www
python3 -m http.server --directory /tmp/phencord-www # then open http://localhost:8000/
```
