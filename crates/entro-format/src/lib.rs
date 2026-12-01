#![forbid(unsafe_code)]

mod metadata;
pub use metadata::{decode_metadata, encode_metadata, Metadata};

use serde::Serialize;
use std::{collections::HashSet, ops::Range};

pub const MAGIC: [u8; 4] = *b"ECHR";
pub const HEADER_SIZE: usize = 32;
pub const ENTRY_SIZE: usize = 48;
pub const GEOM_HEADER_SIZE: usize = 32;
pub const META_MAX: usize = 64 * 1024;
pub const META: [u8; 4] = *b"META";
pub const GEOM: [u8; 4] = *b"GEOM";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("invalid ECHAR magic")]
    InvalidMagic,
    #[error("unsupported ECHAR version {0}.{1}")]
    UnsupportedVersion(u16, u16),
    #[error("truncated {0}")]
    Truncated(&'static str),
    #[error("integer overflow computing {0}")]
    Overflow(&'static str),
    #[error("invalid container directory: {0}")]
    InvalidDirectory(&'static str),
    #[error("resource limit exceeded: {0}")]
    LimitExceeded(&'static str),
    #[error("CRC mismatch for chunk {0}")]
    InvalidChecksum(u32),
    #[error("unsupported chunk kind {0:?}")]
    UnsupportedKind([u8; 4]),
    #[error("unsupported codec {0}")]
    UnsupportedCodec(u8),
    #[error("unsupported schema version {0}")]
    UnsupportedSchema(u16),
    #[error("invalid geometry: {0}")]
    InvalidGeometry(&'static str),
    #[error("invalid reference: {0}")]
    InvalidReference(&'static str),
    #[error("invalid META: {0}")]
    InvalidMetadata(String),
}

#[derive(Debug, Clone)]
pub struct Limits {
    pub stored_file: u64,
    pub decoded_total: u64,
    pub decoded_chunk: u64,
    pub entries: u32,
    pub vertices: u32,
    pub indices: u32,
    pub metadata: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            stored_file: 128 << 20,
            decoded_total: 256 << 20,
            decoded_chunk: 64 << 20,
            entries: 1024,
            vertices: 1_000_000,
            indices: 3_000_000,
            metadata: META_MAX as u64,
        }
    }
}

impl Limits {
    pub fn check_chunk(&self, kind: [u8; 4], size: u64) -> Result<(), Error> {
        if size > self.decoded_chunk {
            return Err(Error::LimitExceeded("decoded chunk bytes"));
        }
        if kind == META && size > self.metadata.min(META_MAX as u64) {
            return Err(Error::LimitExceeded("META bytes"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Header {
    pub major: u16,
    pub minor: u16,
    pub flags: u32,
    pub chunk_count: u32,
    pub directory_offset: u64,
    pub file_size: u64,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Entry {
    #[serde(serialize_with = "serialize_kind")]
    pub kind: [u8; 4],
    pub id: u32,
    pub schema_version: u16,
    pub codec: u8,
    pub flags: u8,
    pub crc32: u32,
    pub offset: u64,
    pub stored_size: u64,
    pub decoded_size: u64,
    pub logical_index: u32,
}

fn serialize_kind<S: serde::Serializer>(kind: &[u8; 4], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&String::from_utf8_lossy(kind))
}

impl Header {
    pub fn write(self, out: &mut Vec<u8>) {
        out.extend(MAGIC);
        out.extend(self.major.to_le_bytes());
        out.extend(self.minor.to_le_bytes());
        out.extend(self.flags.to_le_bytes());
        out.extend(self.chunk_count.to_le_bytes());
        out.extend(self.directory_offset.to_le_bytes());
        out.extend(self.file_size.to_le_bytes());
    }
    pub fn directory_end(self) -> Result<u64, Error> {
        self.directory_offset
            .checked_add(u64::from(self.chunk_count) * ENTRY_SIZE as u64)
            .ok_or(Error::Overflow("directory end"))
    }
}

impl Entry {
    pub fn required(self) -> bool {
        self.flags & 1 != 0
    }
    pub fn range(self) -> Result<Range<usize>, Error> {
        let end = self
            .offset
            .checked_add(self.stored_size)
            .ok_or(Error::Overflow("chunk end"))?;
        Ok(host(self.offset)?..host(end)?)
    }
    pub fn write(self, out: &mut Vec<u8>) {
        out.extend(self.kind);
        out.extend(self.id.to_le_bytes());
        out.extend(self.schema_version.to_le_bytes());
        out.extend([self.codec, self.flags]);
        out.extend(self.crc32.to_le_bytes());
        out.extend(self.offset.to_le_bytes());
        out.extend(self.stored_size.to_le_bytes());
        out.extend(self.decoded_size.to_le_bytes());
        out.extend(self.logical_index.to_le_bytes());
        out.extend(0u32.to_le_bytes());
    }
}

pub fn host(n: u64) -> Result<usize, Error> {
    usize::try_from(n).map_err(|_| Error::Overflow("host index"))
}

pub fn align(n: u64, alignment: std::num::NonZeroU64) -> Result<u64, Error> {
    let alignment = alignment.get();
    n.checked_add((alignment - n % alignment) % alignment)
        .ok_or(Error::Overflow("alignment"))
}

pub fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], Error> {
    let end = offset.checked_add(N).ok_or(Error::Overflow("field end"))?;
    bytes
        .get(offset..end)
        .and_then(|v| v.try_into().ok())
        .ok_or(Error::Truncated("wire field"))
}

pub fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

pub fn parse_header(bytes: &[u8], limits: &Limits) -> Result<Header, Error> {
    if field::<4>(bytes, 0)? != MAGIC {
        return Err(Error::InvalidMagic);
    }
    let header = Header {
        major: u16::from_le_bytes(field(bytes, 4)?),
        minor: u16::from_le_bytes(field(bytes, 6)?),
        flags: u32::from_le_bytes(field(bytes, 8)?),
        chunk_count: u32::from_le_bytes(field(bytes, 12)?),
        directory_offset: u64::from_le_bytes(field(bytes, 16)?),
        file_size: u64::from_le_bytes(field(bytes, 24)?),
    };
    if (header.major, header.minor) != (1, 0) {
        return Err(Error::UnsupportedVersion(header.major, header.minor));
    }
    if header.flags != 0 || header.directory_offset != HEADER_SIZE as u64 || header.chunk_count == 0
    {
        return Err(Error::InvalidDirectory(
            "invalid header flags, directory offset or chunk count",
        ));
    }
    if header.chunk_count > limits.entries || header.file_size > limits.stored_file {
        return Err(Error::LimitExceeded("file bytes or directory entries"));
    }
    if header.directory_end()? > header.file_size {
        return Err(Error::Truncated("directory"));
    }
    Ok(header)
}

/// Parse exactly the directory bytes associated with a parsed header.
pub fn parse_directory(
    bytes: &[u8],
    header: &Header,
    limits: &Limits,
) -> Result<Vec<Entry>, Error> {
    if header.chunk_count > limits.entries {
        return Err(Error::LimitExceeded("directory entries"));
    }
    let expected = host(u64::from(header.chunk_count) * ENTRY_SIZE as u64)?;
    if bytes.len() < expected {
        return Err(Error::Truncated("directory"));
    }
    if bytes.len() != expected {
        return Err(Error::InvalidDirectory("unexpected directory length"));
    }
    bytes
        .chunks_exact(ENTRY_SIZE)
        .map(|row| {
            if u32::from_le_bytes(field(row, 44)?) != 0 {
                return Err(Error::InvalidDirectory("reserved entry field is nonzero"));
            }
            Ok(Entry {
                kind: field(row, 0)?,
                id: u32::from_le_bytes(field(row, 4)?),
                schema_version: u16::from_le_bytes(field(row, 8)?),
                codec: row[10],
                flags: row[11],
                crc32: u32::from_le_bytes(field(row, 12)?),
                offset: u64::from_le_bytes(field(row, 16)?),
                stored_size: u64::from_le_bytes(field(row, 24)?),
                decoded_size: u64::from_le_bytes(field(row, 32)?),
                logical_index: u32::from_le_bytes(field(row, 40)?),
            })
        })
        .collect()
}

/// Validate the directory against the header without accessing payload bytes.
pub fn validate_directory(
    header: &Header,
    entries: &[Entry],
    limits: &Limits,
) -> Result<(), Error> {
    if entries.len() != header.chunk_count as usize {
        return Err(Error::InvalidDirectory("directory count mismatch"));
    }
    if header.chunk_count > limits.entries || header.file_size > limits.stored_file {
        return Err(Error::LimitExceeded("file bytes or directory entries"));
    }
    let mut ids = HashSet::with_capacity(entries.len());
    let mut ranges = Vec::with_capacity(entries.len());
    let mut total = 0u64;
    let mut meta = 0;
    let mut geom = 0;
    for &entry in entries {
        if !entry.kind.iter().all(|&b| (b' '..=b'~').contains(&b))
            || entry.id == 0
            || !ids.insert(entry.id)
            || entry.flags & !1 != 0
            || entry.logical_index != 0
            || entry.offset % 16 != 0
            || entry.stored_size == 0
            || entry.decoded_size == 0
            || (entry.codec == 0 && entry.stored_size != entry.decoded_size)
        {
            return Err(Error::InvalidDirectory(
                "invalid entry fields, alignment, sizes or duplicate ID",
            ));
        }
        let range = entry.range()?;
        if entry.offset < header.directory_end()? || range.end as u64 > header.file_size {
            return Err(Error::InvalidDirectory("payload outside data region"));
        }
        ranges.push(range);
        limits.check_chunk(entry.kind, entry.decoded_size)?;
        total = total
            .checked_add(entry.decoded_size)
            .ok_or(Error::Overflow("aggregate decoded bytes"))?;
        if total > limits.decoded_total {
            return Err(Error::LimitExceeded("aggregate decoded bytes"));
        }
        match entry.kind {
            META | GEOM => {
                if !entry.required() {
                    return Err(Error::InvalidDirectory("META and GEOM must be required"));
                }
                if entry.codec != 0 {
                    return Err(Error::UnsupportedCodec(entry.codec));
                }
                if entry.schema_version != 1 {
                    return Err(Error::UnsupportedSchema(entry.schema_version));
                }
                if entry.kind == META {
                    meta += 1;
                } else {
                    geom += 1;
                }
            }
            kind if entry.required() => return Err(Error::UnsupportedKind(kind)),
            _ => {}
        }
    }
    ranges.sort_unstable_by_key(|range| range.start);
    let mut end = host(header.directory_end()?)?;
    for range in ranges {
        if range.start < end {
            return Err(Error::InvalidDirectory("overlapping payloads"));
        }
        end = range.end;
    }
    if end != host(header.file_size)? || meta != 1 || geom == 0 {
        return Err(Error::InvalidDirectory(
            "expected one META, at least one GEOM and exact file size",
        ));
    }
    Ok(())
}

pub const POSITION: u32 = 1;
pub const NORMAL: u32 = 2;
pub const UV0: u32 = 4;

pub struct GeometryLayout {
    pub offsets: [u32; 4],
    pub data_end: u32,
    pub size: u32,
}

impl GeometryLayout {
    pub fn new(
        vertices: u32,
        indices: u32,
        mask: u32,
        index_type: u8,
        limits: &Limits,
    ) -> Result<Self, Error> {
        if vertices == 0 || indices == 0 || indices % 3 != 0 {
            return Err(Error::InvalidGeometry(
                "expected nonempty vertices and complete triangles",
            ));
        }
        if vertices > limits.vertices || indices > limits.indices {
            return Err(Error::LimitExceeded("vertex or index count"));
        }
        if mask & POSITION == 0 || mask & !(POSITION | NORMAL | UV0) != 0 || index_type > 1 {
            return Err(Error::InvalidGeometry(
                "invalid attribute mask or index type",
            ));
        }
        let mut offsets = [0; 4];
        let mut end = GEOM_HEADER_SIZE as u64;
        let vertices = u64::from(vertices);
        let sizes = [
            vertices * 12,
            if mask & NORMAL != 0 { vertices * 12 } else { 0 },
            if mask & UV0 != 0 { vertices * 8 } else { 0 },
            u64::from(indices) * if index_type == 0 { 2 } else { 4 },
        ];
        for (offset, size) in offsets.iter_mut().zip(sizes) {
            if size != 0 {
                *offset = u32::try_from(end).map_err(|_| Error::Overflow("GEOM offset"))?;
                // Each section except indices has a byte length divisible by four.
                end = end
                    .checked_add(size)
                    .ok_or(Error::Overflow("GEOM section end"))?;
            }
        }
        let padded = align(end, ALIGN_4)?;
        limits.check_chunk(GEOM, padded)?;
        Ok(Self {
            offsets,
            data_end: u32::try_from(end).map_err(|_| Error::Overflow("GEOM data end"))?,
            size: u32::try_from(padded).map_err(|_| Error::Overflow("GEOM size"))?,
        })
    }
}

pub const ALIGN_4: std::num::NonZeroU64 = match std::num::NonZeroU64::new(4) {
    Some(value) => value,
    None => unreachable!(),
};
pub const ALIGN_16: std::num::NonZeroU64 = match std::num::NonZeroU64::new(16) {
    Some(value) => value,
    None => unreachable!(),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_crc_and_alignment() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(align(16, ALIGN_16), Ok(16));
        assert_eq!(align(17, ALIGN_16), Ok(32));
        assert!(matches!(align(u64::MAX, ALIGN_16), Err(Error::Overflow(_))));
    }
}
