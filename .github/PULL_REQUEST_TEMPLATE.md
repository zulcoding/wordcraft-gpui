## What / why

<!-- The change and the reason. One combined PR per batch; list issues closed. -->

Closes #

## Files changed

<!-- Short summary of the main files/modules touched, per issue/commit. -->

## Verification (exact commands + output)

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo check --workspace --all-targets --locked` passes
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes
- [ ] `cargo test --workspace --locked` passes (test count: ___)
- [ ] Bug fix includes a regression test
- [ ] UI/render change smoke-tested (Xvfb or real display), screenshot attached below

## Scope lock

- [ ] GPUI pin unchanged (v0.3.0), or pin change discussed in an issue first (link: ___)
- [ ] egui/eframe still absent from the dependency graph
- [ ] No local `path =` dependencies outside the repo; no secrets or personal .docx files
- [ ] No unbenchmarked performance claims (ms / fps / MB)
- [ ] Evidence attached in this PR — no committed `screenshots-*/` folders
- [ ] AI-generated code/review disclosed below

## Screenshots

<!-- Required for UI/render changes. Delete if not applicable. -->

## Known gaps / limits

<!-- State honestly what this PR does not do. -->

## AI disclosure

- [ ] This PR contains AI-generated code (tool/agent: ___)
- [ ] No AI-generated code
