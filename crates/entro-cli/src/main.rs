#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use entro_decoder::{inspect, validate, Limits};
use std::{
    error::Error,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(version, about = "Encode and verify static ECHAR assets")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate a synthetic asset.
    Fixture {
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        force: bool,
        /// Add a second primitive without optional attributes.
        #[arg(long)]
        multi: bool,
    },
    /// Print the header and directory.
    Inspect {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Verify the full file, including CRC and payload semantics.
    Validate { file: PathBuf },
}

fn main() -> std::process::ExitCode {
    match run(Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("entromesh: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn Error>> {
    let limits = Limits::default();
    match cli.command {
        Command::Fixture {
            output,
            force,
            multi,
        } => {
            let asset = if multi {
                entro_core::multi_primitive()
            } else {
                entro_core::triangle()
            };
            let bytes = entro_encoder::encode(&asset)?;
            validate(&bytes, &limits)?;
            write_atomic(&output, &bytes, force).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", output.display()))
            })?;
        }
        Command::Inspect { file, json } => {
            let index = inspect(&read_bounded(&file, &limits)?, &limits)?;
            let mut stdout = io::stdout().lock();
            if json {
                serde_json::to_writer_pretty(
                    &mut stdout,
                    &serde_json::json!({
                        "magic": "ECHR",
                        "header": index.header,
                        "chunks": index.entries,
                    }),
                )?;
                writeln!(stdout)?;
            } else {
                let header = index.header;
                writeln!(
                    stdout,
                    "ECHR {}.{} | {} bytes | {} chunks | directory at {} | flags {:#x}",
                    header.major,
                    header.minor,
                    header.file_size,
                    header.chunk_count,
                    header.directory_offset,
                    header.flags
                )?;
                writeln!(
                    stdout,
                    "ID KIND SCHEMA CODEC FLAGS CRC32 OFFSET STORED DECODED LOGICAL_INDEX"
                )?;
                for entry in index.entries {
                    writeln!(
                        stdout,
                        "{} {} {} {} {:#x} {:08x} {} {} {} {}",
                        entry.id,
                        String::from_utf8_lossy(&entry.kind),
                        entry.schema_version,
                        entry.codec,
                        entry.flags,
                        entry.crc32,
                        entry.offset,
                        entry.stored_size,
                        entry.decoded_size,
                        entry.logical_index
                    )?;
                }
            }
        }
        Command::Validate { file } => {
            validate(&read_bounded(&file, &limits)?, &limits)?;
            writeln!(io::stdout().lock(), "Valid ECHAR: {}", file.display())?;
        }
    }
    Ok(())
}

fn read_bounded(path: &Path, limits: &Limits) -> Result<Vec<u8>, Box<dyn Error>> {
    let open = File::open(path)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    if open.metadata()?.len() > limits.stored_file {
        return Err(entro_decoder::DecodeError::LimitExceeded("stored file bytes").into());
    }
    let mut bytes = Vec::new();
    open.take(limits.stored_file.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limits.stored_file {
        return Err(entro_decoder::DecodeError::LimitExceeded("stored file bytes").into());
    }
    Ok(bytes)
}

fn write_atomic(path: &Path, bytes: &[u8], force: bool) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if force {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == io::ErrorKind::AlreadyExists {
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "output exists; pass --force to replace it",
                )
            } else {
                error.error
            }
        })?;
    }
    Ok(())
}
