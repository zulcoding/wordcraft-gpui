# Contributing to Wordcraft GPUI

Repository: https://github.com/zulcoding/wordcraft-gpui

This is a public repository. **Anyone can open issues, open pull requests, and comment on / review pull requests** — there are no interaction limits. Be respectful and evidence-based: point at code, logs, screenshots, or measurements, not at people.

## Workflow (Figcraft flow)

1. **One issue = one measurable task.** Every task/step gets a GitHub issue with deliverable, acceptance test, and kill/pivot trigger before work starts.
2. Independent tasks may run **in parallel** (separate branches/worktrees, one commit per issue).
3. Parallel tasks land together in **one combined PR per batch**; the PR closes its issues (`Closes #N`).
4. Branch naming: `feat/<short-name>`, `fix/<short-name>`, `refactor/<short-name>`, `docs/<short-name>`.
5. `main` is branch-protected: a pull request is required before merging. Nobody pushes directly to `main` for normal work (the initial bootstrap commit is the only exception). Maintainers merge with merge commits.

## Hard rules

- **egui = 0.** This frontend must never pull egui/eframe into the dependency graph. CI guards this.
- **No local paths.** No `path = "../..."` or absolute paths outside the repo in any `Cargo.toml`. Dependencies are pinned git revs or registry versions that fetch cleanly on a fresh machine. CI guards this.
- **GPUI is pinned** (tag `v0.3.0`). Do not change the pin without discussing it in an issue first — GPUI is pre-1.0 and breaks API frequently.
- `crates/wc-bridge` stays pure Rust with no GPUI dependency; `crates/wc-gpui` never touches engine internals directly.
- Engine decides layout/fonts, GPUI draws. No GPUI-side line breaking or font fallback.
- No secrets, tokens, personal .docx files, or copyrighted fixtures in code, commits, issues, or PRs. Test fixtures are synthetic or openly licensed.
- Every bug fix needs a regression test that fails before the fix and passes after.

## Before opening a PR

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Optional faster local linking (Linux, issue #2): if `clang` + `lld` are
installed, `cp .cargo/config.toml.example .cargo/config.toml` (the copy is
gitignored). Never commit an active `.cargo/config.toml` forcing a linker —
a fresh clone must build with the default toolchain; CI sets clang/lld via
workflow env only.

Aim for 0 warnings. Rust version is pinned in `rust-toolchain.toml` (local + CI single source of truth). UI/render changes need a smoke test (Xvfb or real display) with screenshot evidence attached to the PR.

## Evidence belongs in the PR, not in Git history

Verification screenshots and logs go in the PR description or comments. Do not commit `screenshots-*/` run folders; `.gitignore` enforces this. Minimal golden fixtures for automated tests are the only exception, and the PR must say why.

## PR description requirements

Use the PR template. Every PR states: what/why, files changed, exact verification (commands + exit codes/test counts — do not paraphrase results you did not run), screenshots for UI/render changes, known gaps stated honestly, and no performance claims (ms/fps/MB) without a benchmark method and measured numbers on named hardware.

## Review rules

Reviewers — human or AI agents — comment directly on the PR. Findings are specific: file/line, what is wrong, what would fix it. Use the standardized verdict format:

```md
## Blocking
- <must fix before merge, or "None">

## Non-blocking
- <suggestions / follow-ups, or "None">

Score: NN/100            <!-- optional -->
Verdict: APPROVE         <!-- or: Verdict: CHANGES REQUESTED -->
```

Every review ends with that explicit final line. The author addresses each finding or rebuts it with evidence; fixes get a re-review before merge. Merge only after the review gate and CI pass. **AI-generated code and AI reviews must be disclosed as such** in the PR description / review comment.

## Commit messages

Imperative mood, scoped, one logical change per commit (one commit per issue in a combined PR):

```
Feat(step-0): portable workspace with pinned engine and GPUI
Docs: add CONTRIBUTING rules and PR template
```
