# ECHAR 1.0 wire format

This is the draft Milestone 01 contract. All multibyte fields are little-endian. Floats are IEEE-754 binary32. File offsets are absolute. GEOM stream offsets are relative to the payload. Geometry uses meters, a right-handed coordinate system, +Y up, +Z forward, and counterclockwise front faces.

## File header

The header is 32 bytes and begins with ASCII `ECHR`.

| Offset | Type | Field | Value |
|---:|---|---|---|
| 0 | bytes[4] | Magic | `ECHR` |
| 4 | u16 | Major | 1 |
| 6 | u16 | Minor | 0 |
| 8 | u32 | Flags | 0 |
| 12 | u32 | Chunk count | Nonzero, limited to 1024 by default |
| 16 | u64 | Directory offset | 32 |
| 24 | u64 | File size | Exact byte count |

## Chunk directory

Each entry occupies 48 bytes.

| Offset | Type | Field | Rule |
|---:|---|---|---|
| 0 | bytes[4] | Kind | Four printable ASCII bytes |
| 4 | u32 | ID | Unique and nonzero |
| 8 | u16 | Schema version | 1 for META and GEOM |
| 10 | u8 | Codec | 0 for raw META and GEOM |
| 11 | u8 | Flags | Bit 0 means required, other bits zero |
| 12 | u32 | CRC | CRC-32/ISO-HDLC of stored payload bytes |
| 16 | u64 | Payload offset | Aligned to 16 bytes |
| 24 | u64 | Stored size | Nonzero |
| 32 | u64 | Decoded size | Nonzero, equals stored size for codec 0 |
| 40 | u32 | Logical index | 0 |
| 44 | u32 | Reserved | 0 |

Payload ranges are disjoint and follow the directory. Inter-payload gaps and any gap after the directory contain zero bytes. The last payload ends at the declared file size. The encoder uses only the padding needed to align each payload. It writes META at ID 1 and GEOM at IDs 2 onward in input primitive order. Entries and payloads are emitted in ascending ID order. The decoder accepts structurally valid reordered entries and returns primitives in ascending ID order.

The `static-v1` profile requires exactly one META and at least one GEOM, all marked required. Required chunks using unknown kinds or unsupported schemas and codecs are rejected. Unknown optional chunks are structurally validated and skipped, and full validation verifies their stored CRC. The core implements raw codec 0. Codec 1 and the NODE, MATL, TEXR, SKEL, ANIM, and LODS chunk kinds are reserved.

## META schema 1

A UTF-8 JSON object of at most 65,536 bytes with no BOM and unique keys in every object. Required strings are `profile` (exactly `static-v1`) and `name` (1–256 UTF-8 bytes). Optional `generator` must be a string when present. Unknown fields are ignored. The encoder emits `profile`, `name`, then `generator` when provided, without insignificant whitespace. Known fields contain descriptive text only. Decoding preserves the declared fields through the metadata API.

## GEOM schema 1

Each payload is one triangle-list primitive.

| Offset | Type | Field | Rule |
|---:|---|---|---|
| 0 | u32 | Vertex count | Nonzero |
| 4 | u32 | Index count | Positive multiple of 3 |
| 8 | u32 | Attribute mask | Bit 0 positions required, bit 1 normals, bit 2 UV0 |
| 12 | u8 | Index type | 0 for u16, 1 for u32 |
| 13 | u8 | Topology | 0 for triangle list |
| 14 | u16 | Reserved | 0 |
| 16 | u32 | Positions offset | 32 |
| 20 | u32 | Normals offset | 0 when absent |
| 24 | u32 | UV0 offset | 0 when absent |
| 28 | u32 | Indices offset | Start of index stream |

The packed planar streams appear in header order. Positions and normals have three f32 components per vertex, and UV0 has two. Float values must be finite, normal length must be within 0.02 of one, and UV values can extend beyond [0,1]. Every index is below the vertex count. The encoder uses u16 when the highest index fits in u16. Streams and the payload end are aligned to four bytes with zero padding. Degenerate triangles are preserved. Consumers can compute bounds directly from positions using `Primitive::bounds`.

## Validation and limits

The default limits are 128 MiB stored file size, 256 MiB aggregate decoded size, 64 MiB single decoded chunk, 1,024 entries, 1,000,000 vertices and 3,000,000 indices per primitive. The 64 KiB META limit is also a wire maximum. Serde JSON applies its default nesting limit to META.

`inspect` checks the complete file layout and container padding. For separately fetched bytes, call `parse_header`, `parse_directory`, and `validate_directory` before handing the exact stored payload slice to `decode_chunk`. `validate` and `decode` check all CRCs and supported payload semantics. `validate` checks geometry without collecting vertex/index arrays. CRC detects accidental corruption. Authentication requires an external integrity mechanism.
