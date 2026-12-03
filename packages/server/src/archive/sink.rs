//! The `.zip` an export writes, on a blocking thread of its own: the export
//! reads the database and storage on the runtime and hands the writer one
//! file at a time, in chunks, through a bounded channel, so neither side
//! holds a file in memory and a slow disk slows the reads instead of
//! growing a buffer.
//!
//! The writer hashes every file as it is written. [`Sink::finish`] ends the
//! archive with `manifest.json` (the manifest the export built, plus every
//! file's path, size and SHA-256) and `SHA256SUMS` (the same sums, the
//! manifest's included, in the format `sha256sum -c` reads).

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufWriter, Seek, Write};

use anyhow::{Context, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use zip::write::{SimpleFileOptions, ZipWriter};

use super::{MANIFEST, SUMS};

/// How many chunks may wait for the writer.
const QUEUE: usize = 16;
/// The size of a chunk read from a stream.
const CHUNK: usize = 256 * 1024;

enum Cmd {
    Begin { path: String, size: Option<u64> },
    Data(Vec<u8>),
    End,
    Finish(serde_json::Map<String, serde_json::Value>),
}

/// One file of the archive, as the manifest lists it.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// A finished archive: the file and its length.
pub struct Finished {
    pub file: File,
    pub size: u64,
    pub entries: usize,
}

pub struct Sink {
    tx: Option<mpsc::Sender<Cmd>>,
    writer: Option<JoinHandle<anyhow::Result<Finished>>>,
}

impl Sink {
    /// A sink writing to a new temporary file, every entry dated `modified`.
    pub fn create(modified: chrono::DateTime<chrono::Utc>) -> anyhow::Result<Self> {
        let file = tempfile::tempfile().context("create the archive's temporary file")?;
        let (tx, rx) = mpsc::channel(QUEUE);
        let writer = tokio::task::spawn_blocking(move || write(file, zip_time(modified), rx));
        Ok(Self {
            tx: Some(tx),
            writer: Some(writer),
        })
    }

    async fn send(&mut self, cmd: Cmd) -> anyhow::Result<()> {
        let sent = match &self.tx {
            Some(tx) => tx.send(cmd).await.is_ok(),
            None => false,
        };
        if sent {
            return Ok(());
        }
        // The writer stopped: its error says why.
        self.tx = None;
        match self.writer.take() {
            Some(writer) => match writer.await.context("the archive writer panicked")? {
                Err(e) => Err(e),
                Ok(_) => bail!("the archive writer stopped early"),
            },
            None => bail!("the archive writer stopped"),
        }
    }

    /// Write a whole file.
    pub async fn file(&mut self, path: &str, bytes: impl Into<Vec<u8>>) -> anyhow::Result<()> {
        let bytes = bytes.into();
        self.begin(path, Some(bytes.len() as u64)).await?;
        if !bytes.is_empty() {
            self.send(Cmd::Data(bytes)).await?;
        }
        self.end().await
    }

    /// Start a file of `size` bytes, if known, written by [`Sink::write`]
    /// and ended by [`Sink::end`].
    pub async fn begin(&mut self, path: &str, size: Option<u64>) -> anyhow::Result<()> {
        self.send(Cmd::Begin {
            path: path.to_string(),
            size,
        })
        .await
    }

    pub async fn write(&mut self, bytes: Vec<u8>) -> anyhow::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.send(Cmd::Data(bytes)).await
    }

    pub async fn end(&mut self) -> anyhow::Result<()> {
        self.send(Cmd::End).await
    }

    /// Write a file from `reader`, `size` bytes if known.
    pub async fn copy(
        &mut self,
        path: &str,
        size: Option<u64>,
        mut reader: impl AsyncRead + Unpin,
    ) -> anyhow::Result<u64> {
        self.begin(path, size).await?;
        let mut total = 0u64;
        loop {
            let mut chunk = vec![0u8; CHUNK];
            let n = reader
                .read(&mut chunk)
                .await
                .with_context(|| format!("read {path}"))?;
            if n == 0 {
                break;
            }
            chunk.truncate(n);
            total += n as u64;
            self.send(Cmd::Data(chunk)).await?;
        }
        self.end().await?;
        Ok(total)
    }

    /// End the archive with `manifest.json`, `manifest` plus a `files` list,
    /// and `SHA256SUMS`.
    pub async fn finish(
        mut self,
        manifest: serde_json::Map<String, serde_json::Value>,
    ) -> anyhow::Result<Finished> {
        self.send(Cmd::Finish(manifest)).await?;
        self.tx = None;
        let writer = self.writer.take().context("the archive writer stopped")?;
        writer.await.context("the archive writer panicked")?
    }
}

fn zip_time(at: chrono::DateTime<chrono::Utc>) -> zip::DateTime {
    use chrono::{Datelike, Timelike};
    zip::DateTime::from_date_and_time(
        at.year().clamp(1980, 2107) as u16,
        at.month() as u8,
        at.day() as u8,
        at.hour() as u8,
        at.minute() as u8,
        at.second() as u8,
    )
    .unwrap_or_default()
}

/// The open file of the writer.
struct Open {
    path: String,
    hasher: Sha256,
    size: u64,
}

fn options(modified: zip::DateTime, size: Option<u64>) -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(modified)
        .unix_permissions(0o644)
        // A file of 4 GiB or more needs the zip64 sizes up front; one of
        // unknown size may be one.
        .large_file(size.is_none_or(|s| s >= u64::from(u32::MAX)))
}

fn write(
    file: File,
    modified: zip::DateTime,
    mut rx: mpsc::Receiver<Cmd>,
) -> anyhow::Result<Finished> {
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let mut entries: Vec<Entry> = Vec::new();
    let mut paths = HashSet::new();
    let mut open: Option<Open> = None;
    while let Some(cmd) = rx.blocking_recv() {
        match cmd {
            Cmd::Begin { path, size } => {
                if open.is_some() {
                    bail!("{path} begins while another file is open");
                }
                if !paths.insert(path.clone()) {
                    bail!("the archive already holds {path}");
                }
                zip.start_file(path.as_str(), options(modified, size))
                    .with_context(|| format!("start {path} in the archive"))?;
                open = Some(Open {
                    path,
                    hasher: Sha256::new(),
                    size: 0,
                });
            }
            Cmd::Data(bytes) => {
                let file = open.as_mut().context("data with no file open")?;
                file.hasher.update(&bytes);
                file.size += bytes.len() as u64;
                zip.write_all(&bytes)
                    .with_context(|| format!("write {} to the archive", file.path))?;
            }
            Cmd::End => {
                let file = open.take().context("a file ends with none open")?;
                entries.push(Entry {
                    path: file.path,
                    size: file.size,
                    sha256: hex::encode(file.hasher.finalize()),
                });
            }
            Cmd::Finish(mut manifest) => {
                if let Some(file) = open {
                    bail!("the archive ends while {} is open", file.path);
                }
                manifest.insert("files".into(), serde_json::to_value(&entries)?);
                let json = serde_json::to_vec_pretty(&manifest)?;
                zip.start_file(MANIFEST, options(modified, Some(json.len() as u64)))?;
                zip.write_all(&json)?;
                entries.push(Entry {
                    path: MANIFEST.to_string(),
                    size: json.len() as u64,
                    sha256: hex::encode(Sha256::digest(&json)),
                });
                let sums: String = entries
                    .iter()
                    .map(|e| format!("{}  {}\n", e.sha256, e.path))
                    .collect();
                zip.start_file(SUMS, options(modified, Some(sums.len() as u64)))?;
                zip.write_all(sums.as_bytes())?;
                let mut out = zip.finish().context("finish the archive")?;
                out.flush()?;
                let mut file = out.into_inner().map_err(|e| e.into_error())?;
                let size = file.stream_position()?;
                file.rewind()?;
                return Ok(Finished {
                    file,
                    size,
                    entries: entries.len() + 1,
                });
            }
        }
    }
    bail!("the export stopped before the archive was finished")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[tokio::test]
    async fn an_archive_lists_every_file_with_its_sum_and_ends_with_the_sums() {
        let at = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let mut sink = Sink::create(at).unwrap();
        sink.file("a.txt", b"hello\n".to_vec()).await.unwrap();
        sink.copy("dir/b.bin", None, &b"xyz"[..]).await.unwrap();
        let mut manifest = serde_json::Map::new();
        manifest.insert("format".into(), "test".into());
        let finished = sink.finish(manifest).await.unwrap();
        assert_eq!(finished.entries, 4);

        let mut zip = zip::ZipArchive::new(finished.file).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().to_string()).collect();
        assert_eq!(names, ["a.txt", "dir/b.bin", MANIFEST, SUMS]);
        let mut text = String::new();
        zip.by_name(MANIFEST)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(manifest["format"], "test");
        assert_eq!(manifest["files"][0]["path"], "a.txt");
        assert_eq!(manifest["files"][0]["size"], 6);
        assert_eq!(
            manifest["files"][0]["sha256"],
            hex::encode(Sha256::digest(b"hello\n"))
        );
        let mut sums = String::new();
        zip.by_name(SUMS)
            .unwrap()
            .read_to_string(&mut sums)
            .unwrap();
        let lines: Vec<&str> = sums.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[2],
            format!(
                "{}  {MANIFEST}",
                hex::encode(Sha256::digest(text.as_bytes()))
            )
        );
    }

    #[tokio::test]
    async fn a_path_written_twice_fails_the_archive() {
        let at = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let mut sink = Sink::create(at).unwrap();
        sink.file("a.txt", b"1".to_vec()).await.unwrap();
        let second = async move {
            sink.file("a.txt", b"2".to_vec()).await?;
            sink.finish(serde_json::Map::new()).await.map(|_| ())
        };
        let err = second.await.unwrap_err();
        assert!(err.to_string().contains("already holds a.txt"), "{err:#}");
    }
}
