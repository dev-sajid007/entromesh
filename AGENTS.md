# Working on EntroMesh

Read SPEC.md before changing the workspace. Implement milestones in order and keep changes scoped to the active milestone. Milestone 01 covers the raw ECHAR 1.0 container and static profile.

Keep runtime crates free of CLI, filesystem, and native importer dependencies. Use explicit little-endian field reads and writes, checked size and offset calculations, and bounded allocation. Every decoder change must preserve error propagation for malformed bytes. Add a regression test for each decoder bug.

Update docs/FORMAT.md and the independent fixture generator for intentional wire changes. Record breaking changes and document schema versions before emitting new schemas.

Run the following Linux CI checks before submitting changes.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```
