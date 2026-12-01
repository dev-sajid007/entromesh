#![forbid(unsafe_code)]

use entro_core::{validate_asset, Asset, Primitive};
use entro_format::{
    align, crc32, encode_metadata, host, Entry, GeometryLayout, Header, Limits, Metadata, ALIGN_16,
    ENTRY_SIZE, GEOM, HEADER_SIZE, META,
};

pub use entro_format::Error as EncodeError;

pub fn encode(asset: &Asset) -> Result<Vec<u8>, EncodeError> {
    encode_with_generator(asset, None)
}

pub fn encode_with_generator(
    asset: &Asset,
    generator: Option<&str>,
) -> Result<Vec<u8>, EncodeError> {
    let limits = Limits::default();
    validate_asset(asset, &limits)?;
    if generator.is_some_and(|value| value.len() > entro_format::META_MAX) {
        return Err(EncodeError::LimitExceeded("META bytes"));
    }
    let meta = encode_metadata(&Metadata {
        profile: "static-v1".into(),
        name: asset.name.clone(),
        generator: generator.map(str::to_owned),
    })?;
    let layouts = asset
        .primitives
        .iter()
        .map(|primitive| {
            GeometryLayout::new(
                primitive.positions.len() as u32,
                primitive.indices.len() as u32,
                primitive.attribute_mask(),
                primitive.index_type(),
                &limits,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut header = Header {
        major: 1,
        minor: 0,
        flags: 0,
        chunk_count: (layouts.len() + 1) as u32,
        directory_offset: HEADER_SIZE as u64,
        file_size: 0,
    };
    let mut end = header.directory_end()?;
    let mut total = 0u64;
    let mut entries = Vec::with_capacity(header.chunk_count as usize);
    for (index, (kind, size)) in std::iter::once((META, meta.len() as u64))
        .chain(layouts.iter().map(|layout| (GEOM, u64::from(layout.size))))
        .enumerate()
    {
        let offset = align(end, ALIGN_16)?;
        end = offset
            .checked_add(size)
            .ok_or(EncodeError::Overflow("file size"))?;
        total = total
            .checked_add(size)
            .ok_or(EncodeError::Overflow("aggregate decoded bytes"))?;
        if end > limits.stored_file || total > limits.decoded_total {
            return Err(EncodeError::LimitExceeded(
                "encoded file or aggregate decoded bytes",
            ));
        }
        entries.push(Entry {
            kind,
            id: (index + 1) as u32,
            schema_version: 1,
            codec: 0,
            flags: 1,
            crc32: 0,
            offset,
            stored_size: size,
            decoded_size: size,
            logical_index: 0,
        });
    }
    header.file_size = end;
    let mut bytes = Vec::with_capacity(host(end)?);
    header.write(&mut bytes);
    bytes.resize(host(header.directory_end()?)?, 0);
    let mut primitives = asset.primitives.iter().zip(&layouts);
    let mut row = Vec::with_capacity(ENTRY_SIZE);
    for (index, mut entry) in entries.into_iter().enumerate() {
        let start = host(entry.offset)?;
        bytes.resize(start, 0);
        if entry.kind == META {
            bytes.extend_from_slice(&meta);
        } else if let Some((primitive, layout)) = primitives.next() {
            write_primitive(primitive, layout, &mut bytes);
        }
        entry.crc32 = crc32(&bytes[start..]);
        row.clear();
        entry.write(&mut row);
        let offset = HEADER_SIZE + index * ENTRY_SIZE;
        bytes[offset..offset + ENTRY_SIZE].copy_from_slice(&row);
    }
    Ok(bytes)
}

fn write_primitive(primitive: &Primitive, layout: &GeometryLayout, bytes: &mut Vec<u8>) {
    let start = bytes.len();
    let index_type = primitive.index_type();
    bytes.extend((primitive.positions.len() as u32).to_le_bytes());
    bytes.extend((primitive.indices.len() as u32).to_le_bytes());
    bytes.extend(primitive.attribute_mask().to_le_bytes());
    bytes.extend([index_type, 0, 0, 0]);
    for offset in layout.offsets {
        bytes.extend(offset.to_le_bytes());
    }
    write_floats(&primitive.positions, bytes);
    if let Some(normals) = &primitive.normals {
        write_floats(normals, bytes);
    }
    if let Some(uv) = &primitive.uv0 {
        write_floats(uv, bytes);
    }
    for &index in &primitive.indices {
        if index_type == 0 {
            bytes.extend((index as u16).to_le_bytes());
        } else {
            bytes.extend(index.to_le_bytes());
        }
    }
    bytes.resize(start + layout.size as usize, 0);
}

fn write_floats<const N: usize>(values: &[[f32; N]], bytes: &mut Vec<u8>) {
    for value in values.iter().flatten() {
        bytes.extend(value.to_le_bytes());
    }
}
