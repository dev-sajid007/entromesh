#![forbid(unsafe_code)]

use entro_core::{validate_float, validate_normal, Asset, Primitive};
use entro_format::{
    crc32, decode_metadata, field, host, parse_directory, parse_header, validate_directory, Entry,
    GeometryLayout, Header, Metadata, GEOM, HEADER_SIZE, META,
};

pub use entro_format::{Error as DecodeError, Limits};

#[derive(Debug)]
pub struct AssetIndex {
    pub header: Header,
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub enum Chunk {
    Metadata(Metadata),
    Geometry(Primitive),
    Skipped,
}

/// Validate the full container structure and padding. Payload CRCs and semantics are unchecked.
pub fn inspect(bytes: &[u8], limits: &Limits) -> Result<AssetIndex, DecodeError> {
    if bytes.len() as u64 > limits.stored_file {
        return Err(DecodeError::LimitExceeded("stored file bytes"));
    }
    let header = parse_header(bytes, limits)?;
    let file_size = host(header.file_size)?;
    if bytes.len() < file_size {
        return Err(DecodeError::Truncated("file"));
    }
    if bytes.len() != file_size {
        return Err(DecodeError::InvalidDirectory(
            "file length exceeds declared size",
        ));
    }
    let directory_end = host(header.directory_end()?)?;
    let entries = parse_directory(&bytes[HEADER_SIZE..directory_end], &header, limits)?;
    validate_directory(&header, &entries, limits)?;

    let mut ranges = entries
        .iter()
        .map(|entry| entry.range())
        .collect::<Result<Vec<_>, _>>()?;
    ranges.sort_unstable_by_key(|range| range.start);
    let mut end = directory_end;
    for range in ranges {
        if bytes[end..range.start].iter().any(|&b| b != 0) {
            return Err(DecodeError::InvalidDirectory("nonzero container padding"));
        }
        end = range.end;
    }
    Ok(AssetIndex { header, entries })
}

/// Decode stored bytes for an entry obtained from a validated directory.
/// Unknown optional chunks are checksummed and returned as Skipped.
pub fn decode_chunk(entry: &Entry, bytes: &[u8], limits: &Limits) -> Result<Chunk, DecodeError> {
    process_chunk(entry, bytes, limits, true)
}

fn process_chunk(
    entry: &Entry,
    bytes: &[u8],
    limits: &Limits,
    collect: bool,
) -> Result<Chunk, DecodeError> {
    if bytes.len() as u64 != entry.stored_size {
        return Err(DecodeError::InvalidDirectory("chunk length mismatch"));
    }
    limits.check_chunk(entry.kind, entry.decoded_size)?;
    if crc32(bytes) != entry.crc32 {
        return Err(DecodeError::InvalidChecksum(entry.id));
    }
    match entry.kind {
        META | GEOM => {
            if entry.codec != 0 {
                return Err(DecodeError::UnsupportedCodec(entry.codec));
            }
            if entry.schema_version != 1 {
                return Err(DecodeError::UnsupportedSchema(entry.schema_version));
            }
            if entry.decoded_size != entry.stored_size {
                return Err(DecodeError::InvalidDirectory("raw chunk size mismatch"));
            }
            if entry.kind == META {
                Ok(Chunk::Metadata(decode_metadata(bytes)?))
            } else {
                Ok(
                    decode_geometry(bytes, limits, collect)?
                        .map_or(Chunk::Skipped, Chunk::Geometry),
                )
            }
        }
        kind if entry.required() => Err(DecodeError::UnsupportedKind(kind)),
        _ => Ok(Chunk::Skipped),
    }
}

pub fn validate(bytes: &[u8], limits: &Limits) -> Result<(), DecodeError> {
    let index = inspect(bytes, limits)?;
    for entry in &index.entries {
        process_chunk(entry, &bytes[entry.range()?], limits, false)?;
    }
    Ok(())
}

pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Asset, DecodeError> {
    decode_with_metadata(bytes, limits).map(|(asset, _)| asset)
}

pub fn decode_with_metadata(
    bytes: &[u8],
    limits: &Limits,
) -> Result<(Asset, Metadata), DecodeError> {
    let mut index = inspect(bytes, limits)?;
    index.entries.sort_unstable_by_key(|entry| entry.id);
    let mut metadata = None;
    let mut primitives = Vec::new();
    for entry in &index.entries {
        match decode_chunk(entry, &bytes[entry.range()?], limits)? {
            Chunk::Metadata(value) => metadata = Some(value),
            Chunk::Geometry(value) => primitives.push(value),
            Chunk::Skipped => {}
        }
    }
    let metadata = metadata.ok_or(DecodeError::InvalidReference("missing META"))?;
    Ok((
        Asset {
            name: metadata.name.clone(),
            primitives,
        },
        metadata,
    ))
}

fn decode_geometry(
    bytes: &[u8],
    limits: &Limits,
    collect: bool,
) -> Result<Option<Primitive>, DecodeError> {
    let vertices = u32::from_le_bytes(field(bytes, 0)?);
    let count = u32::from_le_bytes(field(bytes, 4)?);
    let mask = u32::from_le_bytes(field(bytes, 8)?);
    let [index_type, topology, reserved_low, reserved_high] = field(bytes, 12)?;
    if [topology, reserved_low, reserved_high] != [0; 3] {
        return Err(DecodeError::InvalidGeometry(
            "invalid topology or reserved field",
        ));
    }
    let offsets = [
        u32::from_le_bytes(field(bytes, 16)?),
        u32::from_le_bytes(field(bytes, 20)?),
        u32::from_le_bytes(field(bytes, 24)?),
        u32::from_le_bytes(field(bytes, 28)?),
    ];
    let layout = GeometryLayout::new(vertices, count, mask, index_type, limits)?;
    if offsets != layout.offsets || bytes.len() as u64 != u64::from(layout.size) {
        return Err(DecodeError::InvalidGeometry(
            "incorrect packed offsets or payload length",
        ));
    }

    let [position, normal, uv, index] = offsets.map(|offset| offset as usize);
    let data_end = layout.data_end as usize;
    if bytes[data_end..].iter().any(|&byte| byte != 0) {
        return Err(DecodeError::InvalidGeometry("nonzero GEOM padding"));
    }

    let position_end = [normal, uv, index]
        .into_iter()
        .find(|&offset| offset != 0)
        .ok_or(DecodeError::InvalidGeometry("missing index stream"))?;
    let positions = bytes[position..position_end]
        .chunks_exact(12)
        .map(read_vec::<3>);
    let normals = (normal != 0).then(|| {
        bytes[normal..if uv == 0 { index } else { uv }]
            .chunks_exact(12)
            .map(read_vec::<3>)
    });
    let uv0 = (uv != 0).then(|| bytes[uv..index].chunks_exact(8).map(read_vec::<2>));
    let index_width = if index_type == 0 { 2 } else { 4 };
    let indices = bytes[index..data_end]
        .chunks_exact(index_width)
        .map(|item| {
            if index_type == 0 {
                u32::from(u16::from_le_bytes([item[0], item[1]]))
            } else {
                u32::from_le_bytes([item[0], item[1], item[2], item[3]])
            }
        });

    positions.clone().try_for_each(validate_float)?;
    if let Some(mut values) = normals.clone() {
        values.try_for_each(validate_normal)?;
    }
    if let Some(mut values) = uv0.clone() {
        values.try_for_each(validate_float)?;
    }
    if indices.clone().any(|item| item >= vertices) {
        return Err(DecodeError::InvalidGeometry("index out of range"));
    }

    Ok(collect.then(|| Primitive {
        positions: positions.collect(),
        normals: normals.map(Iterator::collect),
        uv0: uv0.map(Iterator::collect),
        indices: indices.collect(),
    }))
}

fn read_vec<const N: usize>(bytes: &[u8]) -> [f32; N] {
    std::array::from_fn(|index| {
        let base = index * 4;
        f32::from_le_bytes([
            bytes[base],
            bytes[base + 1],
            bytes[base + 2],
            bytes[base + 3],
        ])
    })
}
