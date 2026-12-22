use async_trait::async_trait;
use bytes::Bytes;
use futures_executor::block_on;
use jiff::Timestamp;
use metis_gateway_blob::{BlobError, BlobKey, BlobStore, Limits, PartsId, Presigned, Stored};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::Body;
use metis_gateway_contract::drive::{CompletedPart, DriveError, Transfer};
use metis_gateway_contract::id::AccountId;

use super::{DriveStoreError, arrived, transfer};

#[derive(Clone, Copy)]
enum Held {
    Bytes(u64),
    Nothing,
    Unreachable,
}

#[async_trait]
impl BlobStore for Held {
    fn can_presign(&self) -> bool {
        true
    }

    fn limits(&self) -> Limits {
        unimplemented!()
    }

    async fn put(&self, _: &BlobKey, _: Body, _: u64) -> Result<(), BlobError> {
        unimplemented!()
    }

    async fn get(&self, _: &BlobKey) -> Result<Stored, BlobError> {
        match *self {
            Self::Bytes(size) => Ok(Stored {
                body: Box::pin(futures_util::stream::iter([Ok(Bytes::from_static(
                    b"glaze",
                ))])),
                size,
            }),
            Self::Nothing => Err(BlobError::NotFound),
            Self::Unreachable => Err(BlobError::Backend(BackendError::new("the bucket is away"))),
        }
    }

    async fn delete(&self, _: &[BlobKey]) -> Result<(), BlobError> {
        unimplemented!()
    }

    async fn start_parts(&self, _: &BlobKey) -> Result<PartsId, BlobError> {
        unimplemented!()
    }

    async fn put_part(
        &self,
        _: &BlobKey,
        _: &PartsId,
        _: u32,
        _: Body,
        _: u64,
    ) -> Result<String, BlobError> {
        unimplemented!()
    }

    async fn complete_parts(
        &self,
        _: &BlobKey,
        _: &PartsId,
        _: &[CompletedPart],
    ) -> Result<(), BlobError> {
        unimplemented!()
    }

    async fn abort_parts(&self, _: &BlobKey, _: &PartsId) -> Result<(), BlobError> {
        unimplemented!()
    }

    fn presign_get(&self, _: &BlobKey, _: Timestamp, _: Timestamp) -> Result<String, BlobError> {
        unimplemented!()
    }

    fn presign_put(
        &self,
        _: &BlobKey,
        _: u64,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Presigned, BlobError> {
        unimplemented!()
    }

    fn presign_part(
        &self,
        _: &BlobKey,
        _: &PartsId,
        _: u32,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<String, BlobError> {
        unimplemented!()
    }
}

fn arrival(held: Held) -> Result<(), DriveError> {
    let account = AccountId::try_from("account-odile".to_owned()).unwrap();
    block_on(arrived(&held, &BlobKey::file(&account, "file-4"), 5))
}

#[test]
fn a_single_upload_whose_file_arrived_whole_is_accepted() {
    assert!(arrival(Held::Bytes(5)).is_ok());
}

#[test]
fn a_single_upload_whose_file_never_arrived_is_incomplete() {
    assert!(matches!(
        arrival(Held::Nothing),
        Err(DriveError::UploadIncomplete)
    ));
}

#[test]
fn a_single_upload_of_another_size_than_declared_is_incomplete() {
    assert!(matches!(
        arrival(Held::Bytes(9)),
        Err(DriveError::UploadIncomplete)
    ));
}

#[test]
fn an_unreachable_store_is_a_failure_rather_than_an_incomplete_upload() {
    assert!(matches!(
        arrival(Held::Unreachable),
        Err(DriveError::Backend(_))
    ));
}

#[test]
fn an_unset_transfer_hands_out_links_when_the_store_presigns() {
    assert_eq!(transfer(None, true).unwrap(), Transfer::Links);
}

#[test]
fn an_unset_transfer_relays_when_the_store_cannot_presign() {
    assert_eq!(transfer(None, false).unwrap(), Transfer::Relay);
}

#[test]
fn relay_can_be_forced_on_a_store_that_presigns() {
    assert_eq!(
        transfer(Some(Transfer::Relay), true).unwrap(),
        Transfer::Relay
    );
}

#[test]
fn links_are_refused_on_a_store_that_cannot_presign() {
    assert!(matches!(
        transfer(Some(Transfer::Links), false),
        Err(DriveStoreError::NoLinks)
    ));
}
