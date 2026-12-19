# REVIEW.md

Code review policy, checklist, and GitHub PR review format for **Phencord**.

## In-House Review Policy

Phencord does **not** use external SaaS review bots like CodeRabbit, Greptile, or third-party cloud review apps. All pull request reviews are performed directly by the maintainer's review workflow following this guide and published onto the GitHub PR under the maintainer's GitHub account via `gh`:

1. A structured top-level **Code Review Summary** comment on the PR.
2. Line-anchored **inline review comments** on specific diff lines whenever actionable findings exist.

Keep all PR descriptions, review summaries, and inline comments clean: no external SaaS banners, no marketing footers, and no AI co-author trailers.

## Review Process

1. Inspect the full PR diff against `main`, reading surrounding context in every modified file rather than isolated hunks.
2. Verify PR structure and evidence against `.github/PULL_REQUEST_TEMPLATE.md`:
   - `Problem` states concrete symptoms, root cause, or baseline cost.
   - `Change` summarizes exact per-crate/per-module changes and preserved invariants.
   - Bug fixes and regressions answer the **Three bug questions** and document **Prevention** when applicable.
   - `Verification` includes real proof (check outputs, measured numbers, live logs, or screenshots/video for UI changes), never bare "Tests pass".
3. Audit every technical category in Sections 1-4 below against the source code and check output.
4. Classify each finding by severity:
   - **Blocker** - Crash, memory/UB flaw, security vulnerability, broken build/hook invariant, or `forbid(unsafe_code)` violation. Must be fixed before merge.
   - **Major** - Significant behavioral bug, cross-platform `#[cfg]` break, UI clipping, file-size limit breach, or noticeable regression. Should be fixed before merge.
   - **Minor** - Small edge case, maintainability issue, or suboptimal error handling.
   - **Nit** - Pure style or naming suggestion.
5. Post inline comments on exact diff lines (`POST /repos/aerosstube/phencord/pulls/<N>/reviews` with `event: "COMMENT"`) and one structured top-level summary comment (`gh pr comment <N>`).
6. **Resolution loop:** Every `Blocker` and `Major` finding must be fixed or answered with rationale on its GitHub thread. After new commits are pushed, re-review the updated HEAD commit and post a follow-up verification comment confirming each prior finding is `CLOSED` with `0` unresolved blockers or majors before merge.

## GitHub PR Review Comment Format

### 1. Top-Level Summary Comment Template

```markdown
## Code Review Summary

**Verdict:** `APPROVED` | `CHANGES REQUESTED` · **Merge Risk:** `Low` | `Medium` | `High` · **Reviewed Commit:** `<sha7>` · **Unresolved Findings:** `<N>`

| Review Check | Status | Commit | Notes |
| :--- | :--- | :--- | :--- |
| Code & Correctness Review | Passed / Findings | `<sha7>` | ... |
| Security & FFI Safety Review | Passed / Findings | `<sha7>` | ... |
| Architecture & Performance Review | Passed / Findings | `<sha7>` | ... |
| PR Format, Scope & Verification | Passed / Warnings | `<sha7>` | ... |

<details>
<summary><strong>Walkthrough</strong></summary>

| Layer / File(s) | Summary |
| :--- | :--- |
| `crates/.../file.rs` | Concise summary of behavioral change. |

</details>

<details>
<summary><strong>Pre-merge Checks</strong></summary>

| Check | Status | Explanation |
| :--- | :--- | :--- |
| Title & Branch Conventions | Passed / Failed | Matches Conventional Commits v1.0.0 and summarizes primary change. |
| Description & Verification | Passed / Warning | Has Problem, Change, concrete Verification evidence, and Three bug questions for bug fixes. |
| Out-of-Scope Changes | Passed / Warning | Diff is scoped strictly to the PR goal with zero binaries, secrets, or stray edits. |
| Build, Lint & File Limits | Passed / Failed | `check-file-lines.sh`, `cargo +nightly fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`. |

</details>

<details>
<summary><strong>Security & Architecture Risk</strong></summary>

- **Blast Radius:** ...
- **Trust Boundaries & Controls:** ...
- **FFI & Memory Safety:** ...
- **Rollout & Rollback:** ...

</details>

### Findings

- None (or list grouped by `Blocker` / `Major` / `Minor` / `Nit` with `file:line`, failure scenario, and minimal fix).
```

### 2. Inline Diff Comment Template

Post inline findings via GitHub Pull Request Review API (`event: "COMMENT"`, `side: "RIGHT"`):

```markdown
**[Major] FFI & Hook Safety - <short title>**

<Concrete failure scenario referencing exact symbols and lines.>

**Fix:** <Minimal concrete change, or a GitHub `suggestion` block when exact.>
```

## 1. FFI, Inline Hooks & Minimal `unsafe` Policy

- **No unnecessary `unsafe`:** Never weaken or remove `#![forbid(unsafe_code)]` or `#[forbid(unsafe_code)]` locks. Isolate unavoidable FFI/hook `unsafe` behind the smallest safe wrapper with a `// SAFETY:` comment explaining the upheld invariant.
- **Atomic trampoline publication:** Hooks must attach via `InlineHook::attach_into` or `attach_sret_into`, publishing the trampoline with `Ordering::Release` before patching target prologue bytes.
- **GPUI & native input lifetimes:** Never dereference cached `*mut Window` / `*mut App` outside guarded callbacks; check `settings::is_open()` and `is_window_alive()`, and call `native_input::blur()` on Settings close or tab switch.
- **Alignment & ObjC/Metal safety:** Preserve `write_unaligned` for `StyleRefinement`, `#[repr(C, align(16))]` (`AlignedCaps`) for `UserCapabilities`, immutable `AtomicPtr<FastEntry>` snapshots, and `AutoreleasePool` + `OwnedId` + `NSApp.windows` membership checks in `phencord-backdrop`.
- **Lazy zero-I/O plugins:** Disabled plugins attach zero hooks and do zero background work; hot message hooks never perform synchronous disk I/O.

## 2. Security Boundaries & Host Safety

- **Installer WebView (`phencord-installer`):** Zero `innerHTML` in `installer.html` and `installer.js`, strict CSP, `with_navigation_handler`, `NewWindowResponse::Deny`, `InFlightGuard`, `validate_phoenix_target`, and `https://`-only `validate_external_url`.
- **Updater & Online Themes:** Enforce `https://`, SSRF blocking, timeouts, `redirects(0)`, bounded reads, `resolve_contained`, and SHA-256 verification before archive extraction (blocking Tar-Slip symlinks/hardlinks).
- **Filesystem & Untrusted Imports:** Enforce `resolve_contained`, `0o700` dirs / `0o600` private files on Unix, UNC path rejection in `phencord-backdrop`, and never let `apply_settings_json` overwrite `updates.github_repo` or `safe_mode`.
- **macOS Keychain safety:** Never re-sign `/Applications/Discord Development.app` or modify `/Applications/Discord.app` or `~/Library/Application Support/Vencord`.

## 3. Cross-Platform, Sigscan & Plugin Integrity

- Keep `#[cfg(...)]` code warning-free across macOS, Linux, and Windows under `cargo clippy --workspace --all-targets -- -D warnings`.
- Increment `SCAN_SCHEMA_VERSION` in `phencord-sigscan` whenever scanner structs or cached offsets change.
- Verify WASM and native plugin changes keep host boundaries isolated and fail safely.

## 4. Build, File Limits & Repository Hygiene

- `./scripts/check-file-lines.sh` passes (at most 500 code lines and 2000 test lines per file).
- `cargo +nightly fmt --all -- --check` passes cleanly against `.rustfmt.toml`.
- `cargo test --workspace`, `cargo test -p phencord-sigscan --features all-targets`, and `cargo clippy --workspace --all-targets -- -D warnings` pass with 0 warnings.
- Branch name, commit messages, and PR title satisfy Conventional Commits v1.0.0 (`scripts/check-git-conventions.sh`) with zero AI co-author trailers and no committed `target/`, `dist/`, or `.DS_Store`.
