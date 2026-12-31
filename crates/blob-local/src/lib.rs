use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use futures_util::StreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId, Saved, SentPart, Stored, logged,
    ordered,
};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::{Body, BodyError};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

const UPLOADS: &str = ".uploads";
const PARTIAL: &str = "partial";
const MAX_PARTS: u32 = 10_000;

static JOINS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("the blob directory cannot be used: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct LocalBlobs {
    root: PathBuf,
}

impl LocalBlobs {
    #[must_use]
    pub const fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self, key: &BlobKey) -> PathBuf {
        self.root.join(key.as_str())
    }

    fn uploads(&self, key: &BlobKey) -> PathBuf {
        self.root.join(UPLOADS).join(key.as_str())
    }
}

impl From<LocalError> for BlobError {
    fn from(error: LocalError) -> Self {
        Self::Backend(BackendError::new(error))
    }
}

fn missing(error: std::io::Error) -> BlobError {
    if error.kind() == ErrorKind::NotFound {
        BlobError::NotFound
    } else {
        LocalError::Io(error).into()
    }
}

fn tag(number: u32, size: u64) -> String {
    format!("{number}-{size}")
}

async fn write(path: &Path, mut body: Body, size: u64) -> Result<(), BlobError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await.map_err(LocalError::Io)?;
    }
    let partial = path.with_extension(PARTIAL);
    let mut file = File::create(&partial).await.map_err(LocalError::Io)?;
    let mut written = 0_u64;
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(BackendError::new)?;
        file.write_all(&chunk).await.map_err(LocalError::Io)?;
        written += u64::try_from(chunk.len()).map_err(|_| BlobError::Size {
            expected: size,
            written: u64::MAX,
        })?;
    }
    file.flush().await.map_err(LocalError::Io)?;
    drop(file);
    if written != size {
        fs::remove_file(&partial).await.map_err(LocalError::Io)?;
        return Err(BlobError::Size {
            expected: size,
            written,
        });
    }
    fs::rename(&partial, path).await.map_err(LocalError::Io)?;
    Ok(())
}

async fn open(path: &Path) -> Result<Stored, BlobError> {
    let file = File::open(path).await.map_err(missing)?;
    let size = file.metadata().await.map_err(LocalError::Io)?.len();
    let body: Body = Box::pin(ReaderStream::new(file).map(|chunk| chunk.map_err(BodyError::new)));
    Ok(Stored { body, size })
}

fn absent(removed: std::io::Result<()>) -> Result<(), BlobError> {
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(LocalError::Io(error).into()),
        _ => Ok(()),
    }
}

async fn copy_parts(
    directory: &Path,
    partial: &Path,
    completed: &[CompletedPart],
) -> Result<(), BlobError> {
    let mut joined = File::create(partial).await.map_err(LocalError::Io)?;
    for part in ordered(completed)? {
        let piece = directory.join(part.number.to_string());
        let mut file = File::open(&piece).await.map_err(|error| {
            if error.kind() == ErrorKind::NotFound {
                BlobError::PartsIncomplete
            } else {
                LocalError::Io(error).into()
            }
        })?;
        let size = file.metadata().await.map_err(LocalError::Io)?.len();
        if tag(part.number, size) != part.etag {
            return Err(BlobError::PartsIncomplete);
        }
        tokio::io::copy(&mut file, &mut joined)
            .await
            .map_err(LocalError::Io)?;
    }
    joined.flush().await.map_err(LocalError::Io)?;
    Ok(())
}

async fn join(directory: &Path, path: &Path, completed: &[CompletedPart]) -> Result<(), BlobError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await.map_err(LocalError::Io)?;
    }
    let join = JOINS.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_extension(format!("{PARTIAL}-{join}"));
    if let Err(error) = copy_parts(directory, &partial, completed).await {
        absent(fs::remove_file(&partial).await)?;
        return Err(error);
    }
    fs::rename(&partial, path).await.map_err(LocalError::Io)?;
    absent(fs::remove_dir_all(directory).await)
}

async fn pieces(directory: &Path) -> Result<Vec<SentPart>, BlobError> {
    let mut entries = fs::read_dir(directory).await.map_err(missing)?;
    let mut sent = Vec::new();
    while let Some(entry) = entries.next_entry().await.map_err(LocalError::Io)? {
        let name = entry.file_name();
        let Some(number) = name.to_str().and_then(|name| name.parse().ok()) else {
            continue;
        };
        let size = entry.metadata().await.map_err(LocalError::Io)?.len();
        let etag = tag(number, size);
        sent.push(SentPart {
            part: CompletedPart { number, etag },
            size,
        });
    }
    Ok(sent)
}

#[async_trait]
impl BlobStore for LocalBlobs {
    fn can_presign(&self) -> bool {
        false
    }

    fn limits(&self) -> Limits {
        Limits {
            min_part: 1,
            max_parts: MAX_PARTS,
        }
    }

    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError> {
        logged("put", key, write(&self.path(key), body, size).await)
    }

    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError> {
        logged("get", key, open(&self.path(key)).await)
    }

    async fn delete(&self, keys: &[BlobKey]) -> Result<(), BlobError> {
        for key in keys {
            logged("delete", key, absent(fs::remove_file(self.path(key)).await))?;
        }
        Ok(())
    }

    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError> {
        let created = fs::create_dir_all(self.uploads(key)).await;
        logged(
            "start parts",
            key,
            created.map_err(|error| LocalError::Io(error).into()),
        )?;
        Ok(PartsId::new(key.as_str().to_owned()))
    }

    async fn put_part(
        &self,
        key: &BlobKey,
        _parts: &PartsId,
        number: u32,
        body: Body,
        size: u64,
    ) -> Result<String, BlobError> {
        let directory = self.uploads(key);
        if !fs::try_exists(&directory).await.map_err(LocalError::Io)? {
            return Err(BlobError::NotFound);
        }
        let written = write(&directory.join(number.to_string()), body, size).await;
        logged("put part", key, written)?;
        Ok(tag(number, size))
    }

    async fn sent_parts(
        &self,
        key: &BlobKey,
        _parts: &PartsId,
        _now: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError> {
        logged("list parts", key, pieces(&self.uploads(key)).await)
    }

    async fn complete_parts(
        &self,
        key: &BlobKey,
        _parts: &PartsId,
        completed: &[CompletedPart],
    ) -> Result<(), BlobError> {
        let joined = join(&self.uploads(key), &self.path(key), completed).await;
        logged("complete parts", key, joined)
    }

    async fn abort_parts(&self, key: &BlobKey, _parts: &PartsId) -> Result<(), BlobError> {
        let removed = fs::remove_dir_all(self.uploads(key)).await;
        logged("abort parts", key, absent(removed))
    }

    fn presign_get(
        &self,
        _key: &BlobKey,
        _saved: &Saved,
        _expires_at: Timestamp,
        _now: Timestamp,
    ) -> Result<String, BlobError> {
        Err(BlobError::NoLinks)
    }

    fn presign_part(
        &self,
        _key: &BlobKey,
        _parts: &PartsId,
        _number: u32,
        _expires_at: Timestamp,
        _now: Timestamp,
    ) -> Result<String, BlobError> {
        Err(BlobError::NoLinks)
    }
}
