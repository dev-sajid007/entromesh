# EntroMesh

EntroMesh Milestone 01 implements the draft ECHAR 1.0 container for static triangle meshes. The `static-v1` profile stores one metadata object and a flat list of primitives with identity transforms and a default material. Primitives store positions, optional normals and UV0, and 16- or 32-bit triangle indices.

## Quickstart

Use stable Rust. The declared minimum Rust version is 1.85. Build the CLI and generate a synthetic fixture.

```sh
cargo build --release --locked -p entro-cli
./target/release/entromesh fixture -o triangle.echar
./target/release/entromesh inspect triangle.echar --json
./target/release/entromesh validate triangle.echar
```

Pass `--multi` to generate the two-primitive fixture, or `--force` to replace an existing output. The fixture command validates the encoded bytes and writes through a temporary file beside the destination. Exit codes are 0 for success, 1 for processing errors, and 2 for command-line misuse.

`inspect` checks structure and prints the header and directory. `validate` also checks every stored CRC and validates META and GEOM. The decoder exposes `inspect`, `decode`, `validate`, and `decode_chunk`, with configurable limits. Use `decode_with_metadata` and `encode_with_generator` for the optional generator field.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The synthetic golden files under `fixtures/` are built independently from the wire tables by `python3 fixtures/generate.py`. Integration tests compare the Rust encoder output byte for byte.

The wire format is a draft. The CLI operates on local ECHAR files. GLB import, browser bindings, rendering, scene hierarchies, textures, skinning, animation, compression, and network loading are outside Milestone 01.

See the [wire format](docs/FORMAT.md) and the [technical specification](SPEC.md).
