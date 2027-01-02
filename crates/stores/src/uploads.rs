use metis_gateway_macros::DebugCustom;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::Poll;

use futures_util::{StreamExt, TryStreamExt, stream};
use jiff::{SignedDuration, Timestamp};
use metis_gateway_blob::{BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::Body;
use metis_gateway_contract::drive::Transfer;
use metis_gateway_contract::upload::{PresignedPart, UploadTarget};

use crate::settings::StorageSettings;

#[derive(Debug, thiserror::Error)]
pub enum UploadsError {
    #[error("an upload of {0} parts is more than a part number can count")]
    PartCount(u64),
    #[error("STORAGE_TRANSFER is links, but the blob store hands out no links")]
    NoLinks,
    #[error(
        "files cannot be relayed, because the blob store takes no part under {smallest} bytes and the gateway receives none over {largest}"
    )]
    NoRelay { smallest: u64, largest: u64 },
}

#[derive(Debug, thiserror::Error)]
pub enum PartsError {
    #[error("the upload is missing its file or parts, or they do not match what was declared")]
    Incomplete,
    #[error("the part holds {written} bytes where {expected} were declared")]
    Size { expected: u64, written: u64 },
    #[error(transparent)]
    Backend(#[from] BackendError),
}

impl From<BlobError> for PartsError {
    fn from(error: BlobError) -> Self {
        match error {
            BlobError::PartsIncomplete => Self::Incomplete,
            other => Self::Backend(BackendError::new(other)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    pub key: BlobKey,
    pub id: PartsId,
    pub size: u64,
    pub part_size: u64,
    pub count: u32,
}

impl Parts {
    fn size_of(&self, number: u32) -> Result<u64, PartsError> {
        if number == 0 || number > self.count {
            Err(PartsError::Incomplete)
        } else if number == self.count {
            let before = self.part_size.saturating_mul(u64::from(self.count - 1));
            Ok(self.size.saturating_sub(before))
        } else {
            Ok(self.part_size)
        }
    }
}

const fn transfer(wanted: Option<Transfer>, can_presign: bool) -> Result<Transfer, UploadsError> {
    match (wanted, can_presign) {
        (Some(Transfer::Links), false) => Err(UploadsError::NoLinks),
        (Some(wanted), _) => Ok(wanted),
        (None, true) => Ok(Transfer::Links),
        (None, false) => Ok(Transfer::Relay),
    }
}

const fn largest_part(
    transfer: Transfer,
    received: u64,
    limits: Limits,
) -> Result<u64, UploadsError> {
    match transfer {
        Transfer::Links => Ok(u64::MAX),
        Transfer::Relay if limits.min_part > received => Err(UploadsError::NoRelay {
            smallest: limits.min_part,
            largest: received,
        }),
        Transfer::Relay => Ok(received),
    }
}

fn divided(
    size: u64,
    wanted: u64,
    largest: u64,
    limits: Limits,
) -> Result<(u64, u32), UploadsError> {
    let floor = size.div_ceil(u64::from(limits.max_parts.max(1))).max(1);
    let part_size = wanted.max(limits.min_part).max(floor).min(largest);
    let count = size.div_ceil(part_size).max(1);
    if count > u64::from(limits.max_parts.max(1)) {
        return Err(UploadsError::PartCount(count));
    }
    let count = u32::try_from(count).map_err(|_| UploadsError::PartCount(count))?;
    Ok((part_size, count))
}

async fn arrived(blobs: &dyn BlobStore, key: &BlobKey, size: u64) -> Result<(), PartsError> {
    match blobs.get(key).await {
        Ok(found) if found.size == size => Ok(()),
        Ok(_) | Err(BlobError::NotFound) => Err(PartsError::Incomplete),
        Err(error) => Err(error.into()),
    }
}

#[derive(Debug, Default)]
struct Counted {
    bytes: AtomicU64,
    ended: AtomicBool,
}

impl Counted {
    fn check(&self, expected: u64) -> Result<(), PartsError> {
        let written = self.bytes.load(Ordering::Relaxed);
        if written > expected || (written < expected && self.ended.load(Ordering::Relaxed)) {
            return Err(PartsError::Size { expected, written });
        }
        Ok(())
    }
}

fn counted(body: Body) -> (Body, Arc<Counted>) {
    let count = Arc::new(Counted::default());
    let (seen, end) = (Arc::clone(&count), Arc::clone(&count));
    let body = body
        .inspect_ok(move |chunk| {
            let bytes = u64::try_from(chunk.len()).unwrap_or(u64::MAX);
            seen.bytes.fetch_add(bytes, Ordering::Relaxed);
        })
        .chain(stream::poll_fn(move |_| {
            end.ended.store(true, Ordering::Relaxed);
            Poll::Ready(None)
        }));
    (Box::pin(body), count)
}

#[derive(Clone, DebugCustom)]
pub struct Uploads {
    #[debug(skip)]
    blobs: Arc<dyn BlobStore>,
    transfer: Transfer,
    part_size: u64,
    largest_part: u64,
    link_lifetime: SignedDuration,
}

impl Uploads {
    pub fn new(
        blobs: Arc<dyn BlobStore>,
        settings: &StorageSettings,
        received: u64,
    ) -> Result<Self, UploadsError> {
        let transfer = transfer(settings.transfer, blobs.can_presign())?;
        Ok(Self {
            transfer,
            largest_part: largest_part(transfer, received, blobs.limits())?,
            blobs,
            part_size: settings.part_size,
            link_lifetime: settings.link_lifetime.0,
        })
    }

    pub(crate) const fn transfer(&self) -> Transfer {
        self.transfer
    }

    pub(crate) fn blobs(&self) -> Arc<dyn BlobStore> {
        Arc::clone(&self.blobs)
    }

    pub(crate) fn expiry(&self, now: Timestamp) -> Timestamp {
        now.saturating_add(self.link_lifetime)
            .unwrap_or(Timestamp::MAX)
    }

    fn target(&self, parts: &Parts, now: Timestamp) -> Result<UploadTarget, PartsError> {
        let expires_at = self.expiry(now);
        match self.transfer {
            Transfer::Links => Ok(UploadTarget::Parts {
                parts: (1..=parts.count)
                    .map(|number| {
                        self.blobs
                            .presign_part(&parts.key, &parts.id, number, expires_at, now)
                            .map(|url| PresignedPart { number, url })
                            .map_err(PartsError::from)
                    })
                    .collect::<Result<_, _>>()?,
                expires_at,
            }),
            Transfer::Relay => Ok(UploadTarget::Relay {
                part_count: parts.count,
            }),
        }
    }

    pub(crate) async fn start(
        &self,
        key: BlobKey,
        size: u64,
        now: Timestamp,
    ) -> Result<(Parts, UploadTarget), PartsError> {
        let (part_size, count) =
            divided(size, self.part_size, self.largest_part, self.blobs.limits())
                .map_err(BackendError::new)?;
        let id = self.blobs.start_parts(&key).await?;
        let parts = Parts {
            key,
            id,
            size,
            part_size,
            count,
        };
        match self.target(&parts, now) {
            Ok(target) => Ok((parts, target)),
            Err(error) => {
                self.blobs.abort_parts(&parts.key, &parts.id).await?;
                Err(error)
            }
        }
    }

    pub(crate) async fn write(
        &self,
        parts: &Parts,
        number: u32,
        body: Body,
    ) -> Result<String, PartsError> {
        let size = parts.size_of(number)?;
        let (body, count) = counted(body);
        let written = self
            .blobs
            .put_part(&parts.key, &parts.id, number, body, size)
            .await;
        count.check(size)?;
        Ok(written?)
    }

    async fn sent(
        &self,
        parts: &Parts,
        recorded: Vec<(u32, String)>,
        now: Timestamp,
    ) -> Result<Vec<CompletedPart>, PartsError> {
        let mut sent: Vec<CompletedPart> = if recorded.is_empty() && self.blobs.can_presign() {
            let sent = match self.blobs.sent_parts(&parts.key, &parts.id, now).await {
                Err(BlobError::NotFound) => Vec::new(),
                sent => sent?,
            };
            if sent.iter().map(|sent| sent.size).sum::<u64>() != parts.size {
                return Err(PartsError::Incomplete);
            }
            sent.into_iter().map(|sent| sent.part).collect()
        } else {
            recorded
                .into_iter()
                .map(|(number, etag)| CompletedPart { number, etag })
                .collect()
        };
        sent.sort_by_key(|part| part.number);
        if !sent.iter().map(|part| part.number).eq(1..=parts.count) {
            return Err(PartsError::Incomplete);
        }
        Ok(sent)
    }

    pub(crate) async fn finish(
        &self,
        parts: &Parts,
        recorded: Vec<(u32, String)>,
        now: Timestamp,
    ) -> Result<(), PartsError> {
        match arrived(self.blobs.as_ref(), &parts.key, parts.size).await {
            Err(PartsError::Incomplete) => {
                let sent = self.sent(parts, recorded, now).await?;
                self.blobs
                    .complete_parts(&parts.key, &parts.id, &sent)
                    .await?;
                arrived(self.blobs.as_ref(), &parts.key, parts.size).await
            }
            outcome => outcome,
        }
    }
}

#[cfg(test)]
mod tests;
