use entro_core::{Asset, Primitive};
use entro_decoder::{
    decode, decode_chunk, decode_with_metadata, inspect, validate, Chunk, DecodeError, Limits,
};
use entro_encoder::{encode, encode_with_generator};
use entro_format::{crc32, parse_directory, parse_header, validate_directory, Entry, ENTRY_SIZE};
use proptest::prelude::*;
use std::{fs, process::Command};

const TRIANGLE: &[u8] = include_bytes!("../../../fixtures/triangle.echar");
const MULTI: &[u8] = include_bytes!("../../../fixtures/multi-primitive.echar");

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_entromesh"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn golden_bytes_and_range_decode() {
    let limits = Limits::default();
    for (golden, asset) in [
        (TRIANGLE, entro_core::triangle()),
        (MULTI, entro_core::multi_primitive()),
    ] {
        assert_eq!(encode(&asset).unwrap(), golden);
        assert_eq!(decode(golden, &limits).unwrap(), asset);
        validate(golden, &limits).unwrap();
    }
    let header = parse_header(&TRIANGLE[..32], &limits).unwrap();
    assert_eq!((header.chunk_count, header.file_size), (2, 312));
    let entries = parse_directory(&TRIANGLE[32..128], &header, &limits).unwrap();
    validate_directory(&header, &entries, &limits).unwrap();
    assert_eq!(entries[0].range().unwrap(), 128..169);
    assert_eq!(entries[1].range().unwrap(), 176..312);
    assert_eq!(
        [entries[0].crc32, entries[1].crc32],
        [1332640354, 1135300269]
    );
    assert!(matches!(
        decode_chunk(&entries[1], &TRIANGLE[176..], &limits).unwrap(),
        Chunk::Geometry(primitive) if primitive == entro_core::triangle().primitives[0]
    ));
    assert!(decode_chunk(&entries[1], &TRIANGLE[177..], &limits).is_err());
}

#[test]
fn preserves_generator_and_uses_u32_only_when_needed() {
    let mut asset = entro_core::triangle();
    let primitive = &mut asset.primitives[0];
    primitive.positions.resize(65_537, [0.; 3]);
    primitive.normals = None;
    primitive.uv0 = None;
    primitive.indices[2] = 65_535;
    let limits = Limits::default();
    let bytes = encode(&asset).unwrap();
    let geom = inspect(&bytes, &limits).unwrap().entries[1];
    assert_eq!(bytes[geom.range().unwrap().start + 12], 0);

    asset.primitives[0].indices[2] = 65_536;
    let bytes = encode_with_generator(&asset, Some("Test 🦀")).unwrap();
    let geom = inspect(&bytes, &limits).unwrap().entries[1];
    assert_eq!(bytes[geom.range().unwrap().start + 12], 1);
    let (decoded, meta) = decode_with_metadata(&bytes, &limits).unwrap();
    assert_eq!(decoded, asset);
    assert_eq!(meta.generator.as_deref(), Some("Test 🦀"));
}

#[test]
fn invalid_header_and_directory_fields() {
    let limits = Limits::default();
    for offset in [
        0, 4, 6, 8, 12, 16, 24, 32, 40, 42, 43, 48, 56, 64, 72, 76, 96,
    ] {
        let mut bytes = TRIANGLE.to_vec();
        bytes[offset] ^= 0xff;
        assert!(inspect(&bytes, &limits).is_err(), "offset {offset}");
    }
    for length in 0..TRIANGLE.len() {
        assert!(
            inspect(&TRIANGLE[..length], &limits).is_err(),
            "length {length}"
        );
    }
    let mut bytes = TRIANGLE.to_vec();
    bytes[84..88].copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(DecodeError::InvalidDirectory(_))
    ));
    bytes.copy_from_slice(TRIANGLE);
    bytes[96..104].copy_from_slice(&128u64.to_le_bytes());
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(DecodeError::InvalidDirectory("overlapping payloads"))
    ));
    bytes.copy_from_slice(TRIANGLE);
    bytes[96..104].copy_from_slice(&(u64::MAX - 15).to_le_bytes());
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(DecodeError::Overflow(_))
    ));
    bytes.copy_from_slice(TRIANGLE);
    bytes[169] = 1;
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(DecodeError::InvalidDirectory("nonzero container padding"))
    ));
    let mut trailing = TRIANGLE.to_vec();
    trailing.push(0);
    trailing[24..32].copy_from_slice(&313u64.to_le_bytes());
    assert!(inspect(&trailing, &limits).is_err());
}

fn mutate_geom(offset: usize, replacement: &[u8]) -> Vec<u8> {
    let mut bytes = TRIANGLE.to_vec();
    let start = 176 + offset;
    bytes[start..start + replacement.len()].copy_from_slice(replacement);
    let crc = crc32(&bytes[176..]);
    bytes[92..96].copy_from_slice(&crc.to_le_bytes());
    bytes
}

#[test]
fn malformed_geometry_and_limits_are_reported_after_crc() {
    let limits = Limits::default();
    for (offset, value) in [
        (0, 0u32.to_le_bytes().to_vec()),
        (4, 4u32.to_le_bytes().to_vec()),
        (8, vec![0x87]),
        (12, vec![2]),
        (13, vec![1]),
        (14, vec![1]),
        (16, vec![36]),
        (20, vec![32]),
        (24, vec![0]),
        (28, vec![127]),
        (32, f32::NAN.to_le_bytes().to_vec()),
        (76, 0f32.to_le_bytes().to_vec()),
        (104, f32::INFINITY.to_le_bytes().to_vec()),
        (128, vec![3]),
        (135, vec![1]),
    ] {
        let bytes = mutate_geom(offset, &value);
        assert!(inspect(&bytes, &limits).is_ok());
        assert!(
            matches!(
                validate(&bytes, &limits),
                Err(DecodeError::InvalidGeometry(_))
            ),
            "offset {offset}"
        );
    }
    for constrained in [
        Limits {
            stored_file: 311,
            ..limits.clone()
        },
        Limits {
            decoded_total: 100,
            ..limits.clone()
        },
        Limits {
            decoded_chunk: 135,
            ..limits.clone()
        },
        Limits {
            entries: 1,
            ..limits.clone()
        },
        Limits {
            vertices: 2,
            ..limits.clone()
        },
        Limits {
            indices: 2,
            ..limits.clone()
        },
        Limits {
            metadata: 40,
            ..limits.clone()
        },
    ] {
        assert!(matches!(
            validate(TRIANGLE, &constrained),
            Err(DecodeError::LimitExceeded(_))
        ));
    }
    let oversized = mutate_geom(0, &u32::MAX.to_le_bytes());
    assert!(matches!(
        decode(&oversized, &limits),
        Err(DecodeError::LimitExceeded(_))
    ));
    let mut bytes = TRIANGLE.to_vec();
    bytes[208] ^= 1;
    assert!(inspect(&bytes, &limits).is_ok());
    assert_eq!(
        validate(&bytes, &limits),
        Err(DecodeError::InvalidChecksum(2))
    );
}

fn append_unknown(required: bool) -> Vec<u8> {
    let mut bytes = TRIANGLE.to_vec();
    bytes.splice(128..128, [0; ENTRY_SIZE]);
    bytes[12..16].copy_from_slice(&3u32.to_le_bytes());
    bytes[24..32].copy_from_slice(&369u64.to_le_bytes());
    bytes[48..56].copy_from_slice(&176u64.to_le_bytes());
    bytes[96..104].copy_from_slice(&224u64.to_le_bytes());
    bytes.resize(368, 0);
    bytes.push(42);
    let mut row = Vec::new();
    Entry {
        kind: *b"TEST",
        id: 3,
        flags: u8::from(required),
        schema_version: 99,
        codec: 99,
        crc32: crc32(&[42]),
        offset: 368,
        stored_size: 1,
        decoded_size: 2,
        logical_index: 0,
    }
    .write(&mut row);
    bytes[128..176].copy_from_slice(&row);
    bytes
}

#[test]
fn extension_handling_and_optional_crc() {
    let limits = Limits::default();
    let mut optional = append_unknown(false);
    assert_eq!(decode(&optional, &limits).unwrap(), entro_core::triangle());
    optional[368] = 0;
    assert_eq!(
        validate(&optional, &limits),
        Err(DecodeError::InvalidChecksum(3))
    );
    assert!(matches!(
        validate(&append_unknown(true), &limits),
        Err(DecodeError::UnsupportedKind(_))
    ));
}

#[test]
fn cli_contract() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("asset.echar");
    let path = output.to_str().unwrap();
    assert_eq!(cli(&[]).status.code(), Some(2));
    assert!(cli(&["--help"]).status.success());
    assert!(cli(&["--version"]).status.success());
    assert!(cli(&["fixture", "-o", path]).status.success());
    assert_eq!(fs::read(&output).unwrap(), TRIANGLE);
    let listing = cli(&["inspect", path, "--json"]);
    assert!(listing.status.success());
    let json: serde_json::Value = serde_json::from_slice(&listing.stdout).unwrap();
    assert_eq!(json["chunks"][1]["kind"], "GEOM");
    assert!(cli(&["inspect", path]).status.success());
    assert!(cli(&["validate", path]).status.success());
    assert_eq!(
        cli(&["fixture", "-o", path, "--multi"]).status.code(),
        Some(1)
    );
    assert_eq!(fs::read(&output).unwrap(), TRIANGLE);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    assert!(cli(&["fixture", "-o", path, "--force", "--multi"])
        .status
        .success());
    assert_eq!(fs::read(&output).unwrap(), MULTI);
    assert!(cli(&["fixture", "-o", path, "--force", "--multi"])
        .status
        .success());
    assert_eq!(fs::read(&output).unwrap(), MULTI);
    assert_eq!(
        cli(&["fixture", "-o", dir.path().to_str().unwrap(), "--force"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    fs::write(&output, b"invalid").unwrap();
    assert_eq!(cli(&["validate", path]).status.code(), Some(1));
    assert_eq!(fs::read(&output).unwrap(), b"invalid");
}

proptest! {
    #[test]
    fn arbitrary_small_slices_are_safe(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let limits = Limits::default();
        let _ = inspect(&bytes, &limits);
        let _ = decode(&bytes, &limits);
        let _ = validate(&bytes, &limits);
        let entry = Entry {
            kind: *b"GEOM", flags: 1, id: 2, schema_version: 1, codec: 0,
            crc32: crc32(&bytes), offset: 0, stored_size: bytes.len() as u64,
            decoded_size: bytes.len() as u64, logical_index: 0,
        };
        let _ = decode_chunk(&entry, &bytes, &limits);
    }

    #[test]
    fn generated_assets_round_trip(
        name in "[a-z0-9]{1,40}",
        points in prop::collection::vec(any::<[i16; 3]>(), 3..20),
        normals in any::<bool>(),
        uv in any::<bool>(),
    ) {
        let count = points.len();
        let asset = Asset { name, primitives: vec![Primitive {
            positions: points.into_iter().map(|point| point.map(f32::from)).collect(),
            normals: normals.then(|| vec![[0., 1., 0.]; count]),
            uv0: uv.then(|| vec![[-1., 2.]; count]),
            indices: (0..(count as u32 / 3) * 3).rev().collect(),
        }] };
        let bytes = encode(&asset).unwrap();
        prop_assert_eq!(decode(&bytes, &Limits::default()).unwrap(), asset.clone());
        prop_assert_eq!(encode(&asset).unwrap(), bytes);
    }
}
