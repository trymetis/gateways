use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use futures_util::StreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, Limits, PartsId, Presigned, Stored, logged, ordered,
};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::{Body, BodyError};
use metis_gateway_contract::drive::CompletedPart;
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

const UPLOADS: &str = ".uploads";
const PARTIAL: &str = "partial";
const MAX_PARTS: u32 = 10_000;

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

fn failure(error: std::io::Error) -> BlobError {
    BlobError::Backend(BackendError::new(LocalError::Io(error)))
}

fn missing(error: std::io::Error) -> BlobError {
    if error.kind() == ErrorKind::NotFound {
        BlobError::NotFound
    } else {
        failure(error)
    }
}

fn tag(number: u32, size: u64) -> String {
    format!("{number}-{size}")
}

async fn write(path: &Path, mut body: Body, size: u64) -> Result<(), BlobError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await.map_err(failure)?;
    }
    let partial = path.with_extension(PARTIAL);
    let mut file = File::create(&partial).await.map_err(failure)?;
    let mut written = 0_u64;
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|error| BlobError::Backend(BackendError::new(error)))?;
        file.write_all(&chunk).await.map_err(failure)?;
        written += u64::try_from(chunk.len()).map_err(|_| BlobError::Size {
            expected: size,
            written: u64::MAX,
        })?;
    }
    file.flush().await.map_err(failure)?;
    drop(file);
    if written != size {
        fs::remove_file(&partial).await.map_err(failure)?;
        return Err(BlobError::Size {
            expected: size,
            written,
        });
    }
    fs::rename(&partial, path).await.map_err(failure)
}

async fn open(path: &Path) -> Result<Stored, BlobError> {
    let file = File::open(path).await.map_err(missing)?;
    let size = file.metadata().await.map_err(failure)?.len();
    let body: Body = Box::pin(ReaderStream::new(file).map(|chunk| chunk.map_err(BodyError::new)));
    Ok(Stored { body, size })
}

fn absent(removed: std::io::Result<()>) -> Result<(), BlobError> {
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(failure(error)),
        _ => Ok(()),
    }
}

async fn join(directory: &Path, path: &Path, completed: &[CompletedPart]) -> Result<(), BlobError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await.map_err(failure)?;
    }
    let partial = path.with_extension(PARTIAL);
    let mut joined = File::create(&partial).await.map_err(failure)?;
    for part in ordered(completed)? {
        let piece = directory.join(part.number.to_string());
        let mut file = File::open(&piece).await.map_err(|error| {
            if error.kind() == ErrorKind::NotFound {
                BlobError::PartsIncomplete
            } else {
                failure(error)
            }
        })?;
        let size = file.metadata().await.map_err(failure)?.len();
        if tag(part.number, size) != part.etag {
            return Err(BlobError::PartsIncomplete);
        }
        tokio::io::copy(&mut file, &mut joined)
            .await
            .map_err(failure)?;
    }
    joined.flush().await.map_err(failure)?;
    drop(joined);
    fs::rename(&partial, path).await.map_err(failure)?;
    fs::remove_dir_all(directory).await.map_err(failure)
}

#[async_trait]
impl BlobStore for LocalBlobs {
    fn can_presign(&self) -> bool {
        false
    }

    fn limits(&self) -> Limits {
        Limits {
            max_single: u64::MAX,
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
        logged("start parts", key, created.map_err(failure))?;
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
        if !fs::try_exists(&directory).await.map_err(failure)? {
            return Err(BlobError::NotFound);
        }
        let written = write(&directory.join(number.to_string()), body, size).await;
        logged("put part", key, written)?;
        Ok(tag(number, size))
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
        _expires_at: Timestamp,
        _now: Timestamp,
    ) -> Result<String, BlobError> {
        Err(BlobError::NoLinks)
    }

    fn presign_put(
        &self,
        _key: &BlobKey,
        _size: u64,
        _expires_at: Timestamp,
        _now: Timestamp,
    ) -> Result<Presigned, BlobError> {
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
