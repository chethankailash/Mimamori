# Contributing to Mimamori

Thanks for helping! The project is early (milestone M0), so the best contributions right now are feedback on the
[SRS](docs/SRS.md) and the collector parsers.

## Ground rules
- **Requirements first.** User-visible behavior should trace to an SRS requirement ID (for example FR-014). If it
  doesn't, open an issue to discuss adding one.
- **Keep the crate boundaries** (SRS AC-04). `core` and `collector` never depend on GTK. `app` and `core` use no
  `unsafe`.
- **Never build commands from process data** (FR-054). Never signal a process by PID alone; use `ProcessKey`
  (FR-050).
- **No network code** of any kind (NFR-020).
- **Every user-visible string** goes through `gettext` (NFR-043).

## Before opening a PR
```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
- Add or update tests. Parsers get a fixture under `crates/collector/tests/fixtures/` when you meet a new kernel
  format.
- Add a line to `CHANGELOG.md` under **Unreleased**.
- Keep PRs focused, and reference the requirement IDs they implement in the description.

## Commit messages
Use the imperative mood and keep the subject line to about 72 characters. Example: `collector: parse cgroup v2 memory.stat`.

## Conduct
This project follows the [Code of Conduct](CODE_OF_CONDUCT.md).
