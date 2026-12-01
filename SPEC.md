# EntroMesh — Technical Specification

**Version:** 0.1.0 (Draft)  
**Status:** Proposed / implementation-ready M01  
**Date:** 2026-12-01  
**Primary language:** Rust  
**Primary target:** Browser-based 3D games  
**Asset extension:** `.echar`  
**Project type:** Binary asset format, offline compiler, browser runtime and game-engine adapters

---

## 1. Executive Summary

EntroMesh is a Rust-first asset pipeline designed to deliver animated 3D characters efficiently to web games. It converts authoring assets (initially self-contained glTF 2.0 GLB files) into a versioned, chunked binary format called ECHAR. An independently usable Rust decoder and a WebAssembly runtime load these assets into a Three.js adapter, with an optional native WebGPU renderer planned after the core pipeline is proven.

The project optimizes transfer size, decode latency, time to first visible character, CPU/GPU memory and repeated-character workloads. It does not assume that a new file extension improves FPS: render performance depends on geometry, materials, draw calls, animation, culling and GPU capabilities.

The first production use case is a browser-based open-world city game with many animated NPCs and reusable character assets. The format must remain game-agnostic.

## 2. Goals and Non-goals

### 2.1 Goals

- Define a portable, documented, deterministic little-endian binary format.
- Provide a native Rust CLI for conversion, inspection, validation and benchmarking.
- Support static meshes first, followed by skinned characters, PBR materials, textures, animation and LODs.
- Decode in native Rust and `wasm32-unknown-unknown` with equivalent validation semantics.
- Avoid unnecessary allocations and repeated copies; make buffer ownership explicit.
- Support progressive loading from HTTP Range-capable servers and safe full-file fallback.
- Reuse established geometry and texture codecs instead of inventing incompatible compression algorithms.
- Provide TypeScript and Three.js SDKs, tests, documentation and reproducible benchmarks.

### 2.2 Non-goals

- Replacing Blender or glTF as an authoring/interchange ecosystem.
- Building a complete game engine, networking server, editor, physics engine or gameplay framework.
- Supporting arbitrary FBX/OBJ features in v1; offline conversion through Blender is acceptable.
- Lossless round-trip back to the original authoring document.
- Promising zero-copy browser-to-GPU transfer or a hardware-independent FPS target.
- DRM, executable asset scripts, embedded network URLs or arbitrary shader execution.

## 3. Architecture

```mermaid
flowchart TD
    A[Blender / GLB asset] --> B[Rust importer]
    B --> C[Canonical asset model]
    C --> D[Offline optimization pipeline]
    D --> E[ECHAR encoder / CLI]
    E --> F[Versioned .echar asset]
    F --> G[HTTP CDN or local file]
    G --> H[TypeScript fetch / range scheduler]
    H --> I[Rust WASM decoder]
    I --> J[Three.js adapter]
    I --> K[Optional direct WebGPU renderer]
    J --> L[GPU]
    K --> L
```

The native and WASM decoders share the same format implementation. Importing, mesh simplification and texture encoding are offline tasks. Runtime crates must not depend on native-only importers or filesystem APIs. The renderer is a consumer of decoded data, not a requirement of the container specification.

## 4. Technology Stack

| Layer | Proposed technology |
|---|---|
| Core and CLI | Stable Rust, Cargo workspace, clap, thiserror |
| Geometry / transforms | glam, explicit byte codecs |
| Import | glTF 2.0 / GLB, `gltf` crate or equivalent |
| Geometry optimization | meshoptimizer, Rust bindings or audited portable implementation |
| Optional general compression | LZ4 block (size stored separately) |
| Textures | PNG/JPEG initially; KTX2/Basis Universal later |
| Browser | wasm-bindgen, wasm-pack or equivalent build pipeline, Web Workers |
| SDK | TypeScript, pnpm workspace |
| Renderer M03 | Three.js, WebGL2 baseline |
| Renderer M07 | Optional WebGPU via wgpu/WGSL or browser WebGPU API |
| Playground | Vite + TypeScript + Three.js |
| Tests | cargo test, proptest, cargo-fuzz, Vitest, Playwright |
| Performance | Criterion, browser Performance API, renderer statistics |
| CI | GitHub Actions or equivalent Linux CI |

Dependency versions must be selected and locked at implementation time. The mesh codec's WASM build must be verified before it is a required runtime dependency. Use stable Rust; record the minimum supported Rust version after dependency resolution.

## 5. Repository Layout

```text
entromesh/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── pnpm-workspace.yaml
├── package.json
├── SPEC.md
├── AGENTS.md
├── README.md
├── LICENSE
├── crates/
│   ├── entro-format/       # Wire constants, header, directory, validation
│   ├── entro-core/         # Canonical scene and character data
│   ├── entro-encoder/      # Deterministic serialization
│   ├── entro-decoder/      # Native/WASM decode and resource limits
│   ├── entro-importer/     # Offline GLB import
│   ├── entro-compression/  # Codec abstraction (later)
│   ├── entro-animation/    # Rig/clip utilities (later)
│   ├── entro-wasm/         # wasm-bindgen interface
│   ├── entro-cli/          # Native CLI
│   └── entro-renderer/     # Optional WebGPU renderer (later)
├── packages/
│   ├── sdk/
│   └── three-loader/
├── apps/playground/
├── fixtures/               # Synthetic and redistributable assets only
├── benchmarks/
├── fuzz/
├── tests/
├── docs/
│   ├── FORMAT.md
│   ├── SDK.md
│   └── BENCHMARKS.md
└── .github/workflows/
```

Create only the crates needed by the active milestone. Keep native and WASM dependency trees separate. Suggested dependency direction: `format <- core/encoder/decoder <- CLI/WASM`; importer feeds core and encoder; adapters consume decoder outputs. No circular dependencies.

## 6. ECHAR Wire Format v1.0 (Proposed)

The M01 wire contract below is normative for the initial implementation. Any later chunk schema marked reserved or proposed must be documented and assigned a schema version before use. Do not claim stable v1 compatibility until the format is frozen after conformance testing.

### 6.1 General Rules

- Extension: `.echar`; magic bytes: ASCII `ECHR` (`45 43 48 52`).
- All multibyte numbers use little-endian encoding; floats use IEEE-754 binary32.
- File offsets are absolute unsigned 64-bit byte offsets. Implement checked conversions to host indices. Browser values must be safe integers before JS conversion.
- Header is 32 bytes; chunk directory starts at byte 32 in v1.0. Each directory entry is 48 bytes.
- Chunk payload starts are aligned to 16 bytes. Padding must be zero. Array sections use at least 4-byte alignment.
- No native Rust struct transmutation or dependence on ABI padding. Read and write fields explicitly.
- File size is exact, including padding; no trailing unaccounted bytes. Payloads must be non-overlapping and disjoint from header/directory.
- All indices are zero-based. `0xFFFFFFFF` denotes absent optional references where explicitly documented.
- Coordinates: right-handed, +Y up, +Z asset forward, meters, CCW front faces. Import preserves glTF coordinate/UV semantics. Any source-specific orientation correction is explicit, not inferred.
- Matrices use column-major order; quaternions are XYZW and normalized. TRS composes as T × R × S.

### 6.2 Header (32 bytes)

| Offset | Type | Name | Rule |
|---:|---|---|---|
| 0 | bytes[4] | magic | ECHR |
| 4 | u16 | major | 1 |
| 6 | u16 | minor | 0 |
| 8 | u32 | flags | 0 in v1.0 |
| 12 | u32 | chunk_count | 1–1024 by default |
| 16 | u64 | directory_offset | 32 in v1.0 |
| 24 | u64 | file_size | Exact total file length |

### 6.3 Chunk Directory Entry (48 bytes)

| Offset | Type | Name | Rule |
|---:|---|---|---|
| 0 | bytes[4] | kind | ASCII FourCC |
| 4 | u32 | id | Globally unique nonzero chunk ID |
| 8 | u16 | schema_version | 1 for defined M01 schemas |
| 10 | u8 | codec | 0 = none; 1 = LZ4 block (reserved until M05) |
| 11 | u8 | flags | bit 0 = required; remaining bits zero |
| 12 | u32 | crc32 | CRC-32/ISO-HDLC of stored payload bytes |
| 16 | u64 | offset | Absolute aligned payload offset |
| 24 | u64 | stored_size | Bytes in file |
| 32 | u64 | decoded_size | Exact decoded byte count |
| 40 | u32 | logical_index | 0 in M01; later profile-specific |
| 44 | u32 | reserved | Must be zero |

Raw codec requires `stored_size == decoded_size`. Nonempty chunks only. CRC detects accidental corruption; it is not authentication. Verify trusted deployment integrity with a separately supplied content hash/manifest when necessary.

Unknown required chunk kinds, unsupported required codecs/schema versions, unknown flags or unsupported major/minor versions produce an explicit error. Unknown optional chunks may be skipped only after structural validation; full validation must check stored-byte CRCs even for skipped chunks. Never skip a chunk referenced by required content. A future backward-compatible minor-version policy must be defined before accepting unknown minors.

### 6.4 Chunk Registry

| FourCC | Purpose | First milestone |
|---|---|---|
| `META` | Asset name and metadata | M01 |
| `GEOM` | One mesh primitive, vertex/index streams | M01 |
| `NODE` | Scene hierarchy and primitive references | M02 |
| `MATL` | Metallic-roughness PBR material table | M02 |
| `TEXR` | Embedded image payload / descriptors | M02 |
| `SKEL` | Joint list and inverse bind matrices | M04 |
| `ANIM` | Animation clip and tracks | M04 |
| `LODS` | LOD group mappings and thresholds | M06 |

M01 requires exactly one META and one or more GEOM chunks, all with required bit set. M01 represents a flat set of mesh primitives with identity transforms and a default material; it is a static preview profile, not a complete character profile. Later profiles add explicit references and hierarchy. Future chunk names are reserved, not implicitly supported.

### 6.5 META schema 1

UTF-8 JSON object, no BOM, at most 64 KiB decoded. Required fields: `profile` (string, `static-v1` for M01), `name` (nonempty string, up to 256 UTF-8 bytes). Optional `generator` string. Unknown fields may be ignored. Reject duplicate keys, invalid UTF-8 and invalid field types. Encoder emits fields in fixed order, without insignificant whitespace. No executable code or external paths.

### 6.6 GEOM schema 1

One triangle-list primitive with tightly packed planar streams; no arbitrary stride in M01. Payload begins with a 32-byte header:

| Offset | Type | Field |
|---:|---|---|
| 0 | u32 | vertex_count |
| 4 | u32 | index_count |
| 8 | u32 | attribute_mask (bit0 positions required; bit1 normals; bit2 UV0) |
| 12 | u8 | index_type (0=u16, 1=u32) |
| 13 | u8 | topology (0=triangle list) |
| 14 | u16 | reserved, zero |
| 16 | u32 | positions_offset |
| 20 | u32 | normals_offset (0 if absent) |
| 24 | u32 | uv0_offset (0 if absent) |
| 28 | u32 | indices_offset |

Offsets are relative to the start of decoded GEOM payload. Sections appear in the listed order, packed with zero padding to 4-byte alignment; positions begin at 32. Positions are `vertex_count × 3 × f32`, normals optionally same, UV0 optionally `vertex_count × 2 × f32`, indices `index_count × u16/u32`. Final payload is padded to 4-byte alignment. Reject unrecognized mask bits, malformed offsets, overlaps, out-of-range indices, non-finite floats, zero counts, or index count not divisible by 3. Normals, when present, must be approximately unit length (tolerance 0.02). UVs may extend outside [0,1]. Use checked multiplication/addition for all byte ranges. Encoder chooses u16 only when maximum index fits; otherwise u32. Compute bounds from positions, not untrusted metadata. Degenerate triangles may be preserved in M01 and reported as diagnostics.

### 6.7 Deterministic Encoding

M01: META ID 1, GEOM IDs 2 onward in canonical primitive order; directory sorted by ID; chunks emitted in that order with zero alignment padding. Identical canonical inputs and encoder settings must yield byte-identical output. Later profile-specific ordering may prioritize low LODs for streaming, but must remain deterministic and explicitly documented.

## 7. Canonical Asset Model

Internal types, not wire structs:

```rust
pub struct Asset {
    pub name: String,
    pub primitives: Vec<Primitive>,
}

pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub uv0: Option<Vec<[f32; 2]>>,
    pub indices: Vec<u32>,
}
```

Later milestones extend the model with node hierarchy, material references, textures, skin bindings, vertex tangents, joint indices, weights, clips and LOD groups. Validate all cardinalities and references before encoding. Keep authoring metadata separate from rendering buffers. No ECS dependency in core.

## 8. Import and Optimization Pipeline

### 8.1 GLB Import (M02)

- Support a self-contained GLB with glTF 2.0 triangle primitives; reject unsupported required extensions explicitly.
- Respect buffer/accessor offsets, normalized data, strides and sparse accessors (implement or explicitly reject until supported).
- Support indexed and non-indexed primitives by constructing valid triangle indices when needed.
- Preserve node transforms, mesh instances, PBR base color/metallic/roughness, alpha mode, double-sided flags, UV0 and embedded PNG/JPEG for the declared profile.
- Document extension and material limitations. Never silently omit unsupported features that affect visible appearance.
- Resolve no network URLs or filesystem paths outside the supplied asset; external dependencies are out of scope for the first profile.
- Use Blender offline for FBX/OBJ conversion. Native support is a future decision.

### 8.2 Optimization (M05)

Pipeline: validate → remove unused vertices → deduplicate with all relevant attributes → optimize vertex cache → optional overdraw optimization → optimize vertex fetch → quantize → compress → validate.

Quantized geometry requires a new GEOM schema version specifying component formats, dequantization parameters, normalized interpretation and error bounds. Start with position quantization to u16, then evaluate normals, UVs and skin weights. Do not deduplicate distinct UV seams, normals, tangents or skin weights. Preserve material boundaries. Meshoptimizer encoding requires a documented stream descriptor and codec/version contract before enabling; do not label an arbitrary GEOM payload as meshopt-compressed. Prefer per-stream compression in a new GEOM schema. KTX2 remains a standard embedded image payload, not a new texture compression algorithm. LZ4 block is optional and must be bounded by declared decoded size.

## 9. Character, Material and Animation Profiles

These are design requirements for M02–M04, not yet complete wire schemas. Before implementing a new profile, specify exact field widths, offsets, enums, references, size limits and golden fixtures in FORMAT.md. Do not emit undefined chunks in release builds.

| Chunk | Required semantic content |
|---|---|
| NODE | Parent index, local TRS or matrix (unambiguous), primitive and skin references; acyclic graph |
| MATL | Base color, metallic/roughness, normal/occlusion/emissive parameters, alpha mode/cutoff, texture references |
| TEXR | Image format, byte length, dimensions, sampler and color-space semantics (per usage) |
| SKEL | Ordered joint node references, inverse bind matrices, root reference; joint palette mapping |
| ANIM | Clip name/duration, target node, TRS property, timestamps, values and interpolation |
| LODS | Ordered levels, primitive references, bounds, switching thresholds and quality error metadata |

For M04 support four influences per vertex, normalized weights, JOINTS_0/WEIGHTS_0, independent animation state per instance, idle/walk/run clips, looping and cross-fade. Start with STEP and LINEAR (quaternion slerp for rotations). CUBICSPLINE requires separate support; reject rather than misinterpret. Animation time in seconds, monotonic keyframes, finite values and valid target references. Skinning convention in mesh-local space: `inverse(meshWorld) * jointWorld * inverseBindMatrix`, consistent with the imported bind pose. Validate against an animated GLB reference at representative sample times. GPU skinning is provided by the adapter/backend where supported; it does not eliminate CPU pose updates.

Textures: color/emissive textures use sRGB interpretation; normal/metallic/roughness/occlusion use linear data. Use standard PBR shading and preserve material usage semantics. KTX2 transcode selection depends on GPU capabilities. Browser fallback must be documented; do not promise arbitrary compressed textures work on all devices.

## 10. Rust Public API

Illustrative target interface (not an existing package):

```rust
pub fn inspect(bytes: &[u8], limits: &Limits)
    -> Result<AssetIndex, DecodeError>;

pub fn decode(bytes: &[u8], limits: &Limits)
    -> Result<Asset, DecodeError>;

pub fn encode(asset: &Asset)
    -> Result<Vec<u8>, EncodeError>;
```

Implement `parse_header`, `parse_directory`, `validate_directory`, `decode_chunk` and `validate_asset` separately. For range loading, expose a directory-based chunk decoder that receives exactly the stored bytes and validates against a previously validated entry. `inspect` validates container structure, not necessarily every payload; `validate` decodes/validates all supported required chunks and verifies all CRCs. Errors must have stable categories: invalid magic/version, truncation, overflow, invalid directory, limit exceeded, invalid checksum, unsupported codec/schema, invalid geometry, invalid references, and IO.

## 11. CLI Specification

| Command | Behavior | Milestone |
|---|---|---|
| `entromesh fixture -o triangle.echar` | Generate deterministic synthetic static asset | M01 |
| `entromesh inspect file.echar [--json]` | Header, chunk table, sizes, codecs | M01 |
| `entromesh validate file.echar` | Full integrity and semantic checks | M01 |
| `entromesh convert player.glb -o player.echar` | Import and encode | M02 |
| `entromesh preview player.echar` | Optional local preview server or documented playground workflow | M03 |
| `entromesh optimize in.echar -o out.echar` | Offline optimization | M05 |
| `entromesh lod in.echar -o out.echar --levels 3` | LOD generation | M06 |
| `entromesh benchmark ...` | Reproducible comparisons | M08 |

Use `--help`, `--version`, actionable stderr errors and machine-readable JSON for inspect. Exit 0 on success, 1 on processing failure, 2 on CLI misuse. No partial output on failure: write temporary file in target directory, then rename after validation. Reject overwrite unless `--force` explicitly provided. Never silently mutate input.

## 12. Browser Runtime and TypeScript SDK

### 12.1 Responsibilities

- TypeScript owns fetch, cache, cancellation, worker lifecycle, renderer integration and public promises.
- Rust WASM owns binary validation, bounded decoding and canonical numeric data.
- First integration uses copied, owned typed arrays for safety; measure copy cost before optimizing.
- A worker transfers owned `ArrayBuffer`s back to main thread. WASM linear memory itself is not assumed transferable. Never retain unsafe live views across allocations or memory growth; if optimized views are introduced, document lifetimes and reacquire views as necessary.
- WASM single-threaded baseline. Optional SIMD/multithread variants require feature detection and fallback; SharedArrayBuffer deployment must meet cross-origin isolation requirements where applicable.

### 12.2 Proposed API

```ts
import { ECharLoader } from '@entromesh/three-loader';

const loader = new ECharLoader();
const character = await loader.loadAsync('/assets/player.echar');
scene.add(character.scene);
character.play('walk'); // M04

// Application render loop:
character.update(deltaSeconds);

// At teardown:
character.dispose();
```

`loadAsync(url, { signal, onProgress })` returns an `ECharAsset` handle. M03 implements static `scene`, `update` (no-op for static assets) and idempotent `dispose`; `play` arrives in M04 and reports missing clips clearly. SDK types expose progress stages: fetch, decode, upload/prepare and ready. Use reference-counted shared geometry/textures/materials; release them only after the last instance or cache reference is released. Asset instance animation state must not be shared accidentally.

## 13. Three.js Adapter and Renderer

M03 builds BufferGeometry with typed position, normal, UV and index attributes, MeshStandardMaterial/default material, correct node transforms and bounds. Generate normals only when required by the supported material profile. Use Three.js animation mixers and independent skeletons for M04. Share immutable geometry/materials and textures when compatible. Do not use ordinary InstancedMesh as a drop-in solution for independently animated SkinnedMesh instances.

M07 investigates palette textures/storage buffers, instanced GPU skinning, frustum culling, distance-based animation update rates and draw batching. Optional custom WebGPU renderer has its own shader/material compatibility profile. It must not block the Three.js baseline. Feature-detect WebGPU and fall back to the supported WebGL2 adapter; report unsupported devices gracefully.

## 14. LOD and Asset Streaming (M06)

Generate LODs offline with configurable triangle/error budgets. Initial example: LOD0 40k, LOD1 10k, LOD2 1k triangles; actual budgets depend on character silhouette, skin weights, UVs and device. Switch by projected screen size with hysteresis; keep old level visible until replacement is ready. Preserve bounds, rig compatibility, material mapping and acceptable visual error. Independent per-instance LOD is required.

For progressive loading, fetch bytes 0–31, then the full directory, then required metadata/dependency chunks and low-detail geometry. Before M06 release, define exact LODS dependency references and required chunks for first visible pose. Validate Content-Range and total file length on 206; reject mismatches. Use strong ETag/If-Range or immutable content-addressed URLs so chunks from different revisions cannot mix. If server returns 200, switch to a bounded full-download path. Serve range assets without HTTP content transformation that changes byte offsets. Cancel obsolete requests and bound in-flight bytes. Provide full-file loading as a compatibility path. CORS must allow required requests and expose relevant response headers for cross-origin CDNs.

## 15. Security and Resource Limits

Treat every file and response as untrusted. The decoder must never panic on malformed input, read out of bounds, allocate based on unchecked sizes, or silently accept unsupported required semantics. No arbitrary external references or executable content. Use safe Rust wherever possible; audit and isolate any codec FFI/unsafe sections.

Default configurable limits (engineering policy, not measured capacities):

| Resource | Default |
|---|---:|
| Stored file | 128 MiB |
| Aggregate decoded chunks | 256 MiB |
| Single decoded chunk | 64 MiB |
| Directory entries | 1024 |
| Vertices per primitive | 1,000,000 |
| Indices per primitive | 3,000,000 |
| META bytes | 64 KiB |
| Joints per skin (future) | 256 |
| Image dimensions (future) | 4096 × 4096 |

Check limits before allocation/decompression, including multiplication overflow, total bytes across concurrent assets, texture decoded memory, animation key counts and hierarchy depth. The future profiles must define their own concrete budgets before release. A decoder's default aggregate limit is not a browser-wide memory budget: SDK needs independent concurrent-load/cache budgets. Detect cycles iteratively or with bounded depth. Verify file and chunk lengths; reject overlapping ranges, invalid references and NaNs. Use fuzzing on native parser/decoder and cross-target conformance tests. CRC is not a substitute for safe parsing.

## 16. Performance and Benchmark Protocol

Compare against (A) original GLB and (B) optimized GLB with equivalent Meshopt/quantization/KTX2 settings where applicable. Use identical source models, animation states, triangle budgets, material quality, viewport, camera, device and renderer when isolating format effects. Compare custom rendering separately from container effects. Include at least static, single rigged and shared-asset crowd scenarios. Record CPU, GPU, RAM, OS/browser, library versions, network profile, viewport and dataset hashes. Run cold and warm cache separately, at least 10 repetitions per load condition; report median and p95 where meaningful. For steady rendering record frame times over a fixed interval after warm-up, including p95 frame time and draw calls. Do not equate JS buffer creation time with completed GPU upload.

| Metric | Initial engineering objective (not verified) |
|---|---|
| Transfer bytes | 50–80% lower than unoptimized GLB where quality permits |
| Optimized GLB baseline | Seek parity or measurable improvement, not assumed superiority |
| Time to first visible character | Lower than baseline on representative network |
| Frame time | Aim for 16.7 ms budget for 60 FPS on a declared desktop test device |
| Crowd scenario | Evaluate 100 animated visible NPCs with explicit LOD/rig budgets |
| Memory | Report peak/steady JS, WASM and estimated GPU buffer/texture bytes separately |
| Quality | Record triangle counts, visual comparisons and quantization/skinning error |

No performance claim becomes a release statement until reproduced. If optimized GLB is equally fast or faster, document the result and retain ECHAR only where its streaming/layout/control benefits justify maintenance.

## 17. Development Milestones

| ID | Scope | Acceptance gate |
|---|---|---|
| M01 | Core wire format, fixture, CLI | Byte-exact golden files; round-trip; invalid input tests; deterministic output |
| M02 | GLB converter, scene/material/texture schemas | Supported static GLBs match source appearance/transforms; unsupported features reported |
| M03 | WASM runtime and Three.js loader | Static assets visible in browser, native/WASM parity, abort and disposal tests |
| M04 | Skeleton and animations | Rigged GLB/ECHAR sample poses match within documented tolerance; independent instances |
| M05 | Quantization, mesh codecs, KTX2 | Validated codec schemas, WASM compatibility, quality and size comparisons |
| M06 | LOD and streaming | Low LOD first, safe 206/200 handling, cancellation, correct LOD transitions |
| M07 | GPU rendering research | Controlled crowd benchmark, fallback, documented renderer limits |
| M08 | Game integration and release | Reproducible GLB comparisons, conformance suite, documented public SDK |

Implement milestones sequentially. Freeze supported wire schemas before public compatibility promises. Maintain an ADR for significant changes.

## 18. M01 — Implementation Specification

### 18.1 Deliverables

Create Cargo workspace with `entro-format`, `entro-core`, `entro-encoder`, `entro-decoder`, `entro-cli`. Implement only META and GEOM schema 1, raw codec, deterministic encoder and safe parser. No GLB import, WASM bindings, graphics dependencies, animations, compression or network in M01. Add docs/FORMAT.md, README quickstart, fixtures, unit/integration/property tests and CI.

### 18.2 Suggested Tasks

1. Initialize workspace, crate dependency graph and error model.
2. Implement endian readers/writers and wire constants with checked offsets.
3. Implement header and directory validation, CRC, default limits.
4. Implement canonical primitive validation and META/GEOM serialization.
5. Implement decode and inspect APIs; expose CLI fixture, inspect, validate.
6. Generate deterministic triangle and multi-primitive fixtures; add independent golden byte checks.
7. Test malformed inputs and run formatting, lints and workspace tests. Document unsupported features.

### 18.3 Initial Setup Commands

```bash
# Linux; Rust toolchain and cargo installed first
rustup component add rustfmt clippy
mkdir entromesh && cd entromesh
mkdir -p crates docs fixtures tests
cargo new --lib crates/entro-format
cargo new --lib crates/entro-core
cargo new --lib crates/entro-encoder
cargo new --lib crates/entro-decoder
cargo new --bin crates/entro-cli
```

Create root Cargo.toml:

```toml
[workspace]
resolver = "2"
members = [
  "crates/entro-format",
  "crates/entro-core",
  "crates/entro-encoder",
  "crates/entro-decoder",
  "crates/entro-cli",
]

[workspace.package]
edition = "2021"
version = "0.1.0"
```

Set CLI binary name to `entromesh` via `[[bin]]` in its manifest. Crates may inherit workspace metadata explicitly. Configure dependencies after selecting compatible versions. After M01 implementation:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p entro-cli
./target/release/entromesh fixture -o fixtures/triangle.echar
./target/release/entromesh inspect fixtures/triangle.echar --json
./target/release/entromesh validate fixtures/triangle.echar
```

### 18.4 Acceptance Tests

| Test | Required result |
|---|---|
| Golden fixture | Exact independently checked header, directory, payload offsets, CRC and bytes |
| Round-trip | Positions/normals/UV/indices and metadata preserved |
| Determinism | Identical inputs produce identical files across repeated executions |
| Header errors | Bad magic, version, flags, file size and truncation rejected |
| Directory errors | Duplicate IDs, overlap, misalignment, out-of-range offset and integer overflow rejected |
| Geometry errors | Invalid topology, index bounds, offsets, nonfinite values, masks and cardinalities rejected |
| Security limits | Oversized counts/lengths rejected before allocation |
| Checksums | One-byte payload corruption rejected |
| Unknown chunks | Optional unreferenced unknown kind handled; required unknown kind rejected |
| CLI | Correct exit codes, valid JSON, no unwanted overwrite or partial output |
| Property tests | Arbitrary small byte slices do not panic; valid generated assets round-trip |
| CI | Format, clippy and tests all pass on Linux |

Do not start M02 until M01 tests pass. Build a minimal native fixture before adding a browser UI.

## 19. Future Extensions

Potential extensions: `.emesh` geometry-only container, `.eanim` animation library, `.etex` texture container, `.emat` material library, `.eworld` world-cell asset manifest. These are not aliases for ECHAR or supported formats in v1. Each needs its own magic/profile, explicit dependency semantics and conformance tests. Consider shared skeletons, morph targets, animation compression, texture atlases, meshlets, crowds and content-addressed asset packs only after profiling. Do not create new extensions without a demonstrated need.

## 20. Licensing and Distribution

Proposed project license: MIT OR Apache-2.0, subject to owner approval. Audit third-party codec and texture tools; document attribution and redistribution terms. Keep all fixtures synthetic or permissively licensed. Publish Rust crates and npm packages only after checking package-name availability and API stability. No trademark or namespace availability is implied.

## 21. Definition of Done and Agent Rules

- Work only on the current milestone; do not introduce speculative dependencies.
- Keep the wire contract, tests and implementation synchronized; update FORMAT.md and record breaking changes.
- Prefer safe Rust, explicit error propagation and checked arithmetic; no `unwrap()`/`expect()` on untrusted parsing paths.
- Add regression tests for every decoder bug. Do not weaken validation to make fixtures pass.
- Avoid unnecessary copies but never trade memory safety for a marketing claim.
- Report actual commands run, outcomes, limitations and next steps. Do not claim unexecuted tests passed.
- At milestone completion deliver implementation summary, changed files, tests, reproducible commands and known issues.

### Initial implementation instruction

> Read SPEC.md. Implement only M01 with the specified binary layout. Create the Cargo workspace and five required crates, deterministic fixture generation, inspect/validate CLI commands, golden fixtures, parser limits, malformed-input tests and documentation. Run formatting, clippy and tests. Do not begin GLB import, WASM or rendering until M01 acceptance criteria pass. Report any spec ambiguity or deviations explicitly.

## 22. Reference Documentation

- Khronos glTF extension registry: https://github.com/KhronosGroup/glTF/tree/main/extensions
- Meshoptimizer: https://github.com/zeux/meshoptimizer
- Khronos mesh quantization: https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_mesh_quantization
- Three.js GLTFLoader (reference baseline): https://threejs.org/docs/pages/GLTFLoader.html
- wasm-bindgen: https://wasm-bindgen.github.io/wasm-bindgen/
- WebGPU: https://www.w3.org/TR/webgpu/

These references guide interoperability and benchmarking; ECHAR is a proposed independent format, not a ratified standard.
