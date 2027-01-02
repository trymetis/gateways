use async_trait::async_trait;
use bytes::Bytes;
use futures_executor::block_on;
use metis_gateway_blob::{Saved, SentPart, Stored};
use metis_gateway_contract::id::AccountId;

use super::*;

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

    async fn sent_parts(
        &self,
        _: &BlobKey,
        _: &PartsId,
        _: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError> {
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

    fn presign_get(
        &self,
        _: &BlobKey,
        _: &Saved,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<String, BlobError> {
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

fn arrival(held: Held) -> Result<(), PartsError> {
    let account = AccountId::try_from("account-odile".to_owned()).unwrap();
    block_on(arrived(&held, &BlobKey::file(&account, "file-4"), 5))
}

#[test]
fn an_upload_whose_file_arrived_whole_is_accepted() {
    assert!(arrival(Held::Bytes(5)).is_ok());
}

#[test]
fn an_upload_whose_file_never_arrived_is_incomplete() {
    assert!(matches!(
        arrival(Held::Nothing),
        Err(PartsError::Incomplete)
    ));
}

#[test]
fn an_upload_of_another_size_than_declared_is_incomplete() {
    assert!(matches!(
        arrival(Held::Bytes(9)),
        Err(PartsError::Incomplete)
    ));
}

#[test]
fn an_unreachable_store_is_a_failure_rather_than_an_incomplete_upload() {
    assert!(matches!(
        arrival(Held::Unreachable),
        Err(PartsError::Backend(_))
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
        Err(UploadsError::NoLinks)
    ));
}

const BUCKET: Limits = Limits {
    min_part: 5_242_880,
    max_parts: 10_000,
};
const FOLDER: Limits = Limits {
    min_part: 1,
    max_parts: 10_000,
};
const LAMBDA: u64 = 4_500_000;

#[test]
fn a_relayed_file_is_cut_into_parts_the_gateway_can_receive() {
    let largest = largest_part(Transfer::Relay, LAMBDA, FOLDER).unwrap();
    assert_eq!(
        divided(28_000_000, 16_777_216, largest, FOLDER).unwrap(),
        (4_500_000, 7)
    );
}

#[test]
fn a_file_sent_by_link_is_cut_as_set_whatever_the_gateway_can_receive() {
    let largest = largest_part(Transfer::Links, LAMBDA, BUCKET).unwrap();
    assert_eq!(
        divided(28_000_000, 16_777_216, largest, BUCKET).unwrap(),
        (16_777_216, 2)
    );
}

#[test]
fn relay_is_refused_where_the_store_takes_no_part_the_gateway_can_receive() {
    assert!(matches!(
        largest_part(Transfer::Relay, LAMBDA, BUCKET),
        Err(UploadsError::NoRelay {
            smallest: 5_242_880,
            largest: 4_500_000
        })
    ));
}

#[test]
fn a_file_of_more_relayed_parts_than_the_store_counts_is_refused() {
    assert!(divided(45_000_000_000, 1, LAMBDA, FOLDER).is_ok());
    assert!(matches!(
        divided(45_000_000_001, 1, LAMBDA, FOLDER),
        Err(UploadsError::PartCount(10_001))
    ));
}
