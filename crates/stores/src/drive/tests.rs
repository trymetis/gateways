use async_trait::async_trait;
use bytes::Bytes;
use futures_executor::block_on;
use jiff::Timestamp;
use metis_gateway_blob::{BlobError, BlobKey, BlobStore, Limits, PartsId, Presigned, Stored};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::Body;
use metis_gateway_contract::drive::{
    CompletedPart, Drive, DriveError, EntryUpdate, NewUpload, Transfer, Upload,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::AccountId;

use super::{DriveStoreError, StoredDrive, arrived, transfer};
use crate::settings::DriveSettings;
use crate::studio::{Studio, account, body, id};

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

fn drive(studio: &Studio) -> StoredDrive {
    StoredDrive::new(
        studio.sql.clone(),
        studio.blobs.clone(),
        studio.platform.clone(),
        DriveSettings::from_vars(&std::collections::HashMap::new()).unwrap(),
    )
    .unwrap()
}

async fn started(drive: &StoredDrive, parent: Option<&str>) -> (Upload, CompletedPart) {
    let upload = drive
        .start_upload(
            &account(),
            NewUpload {
                parent: parent.map(id),
                name: id("firing-log.txt"),
                size: 5,
                media_type: id("text/plain"),
            },
        )
        .await
        .unwrap();
    let part = drive
        .write_part(&account(), &upload.id, 1, body(b"glaze"))
        .await
        .unwrap();
    (upload, part)
}

#[tokio::test]
async fn an_upload_into_a_folder_deleted_meanwhile_is_refused() {
    let studio = Studio::open().await;
    let drive = drive(&studio);
    let folder = drive
        .create_folder(&account(), None, id("Kiln"))
        .await
        .unwrap();
    let (upload, part) = started(&drive, Some(folder.id.as_str())).await;
    drive.delete(&account(), &folder.id).await.unwrap();
    assert!(matches!(
        drive
            .complete_upload(&account(), &upload.id, vec![part])
            .await,
        Err(DriveError::UploadNotFound)
    ));
}

#[tokio::test]
async fn an_upload_refused_for_its_name_completes_once_the_name_is_free() {
    let studio = Studio::open().await;
    let drive = drive(&studio);
    let (first, part) = started(&drive, None).await;
    let taken = drive
        .complete_upload(&account(), &first.id, vec![part])
        .await
        .unwrap();
    let (second, part) = started(&drive, None).await;
    let refused = drive
        .complete_upload(&account(), &second.id, vec![part.clone()])
        .await;
    drive
        .update(
            &account(),
            &taken.id,
            EntryUpdate {
                name: Some(id("firing-log-1.txt")),
                parent: Edit::Keep,
            },
        )
        .await
        .unwrap();
    let completed = drive
        .complete_upload(&account(), &second.id, vec![part])
        .await;
    assert!(matches!(refused, Err(DriveError::NameTaken)));
    assert_eq!(completed.unwrap().name, id("firing-log.txt"));
}

#[tokio::test]
async fn a_part_of_another_size_than_declared_names_both_sizes() {
    let studio = Studio::open().await;
    let drive = drive(&studio);
    let (upload, _) = started(&drive, None).await;
    let mut found = Vec::new();
    for bytes in [&b"slip"[..], b"glazes"] {
        if let Err(DriveError::PartSize { expected, written }) = drive
            .write_part(&account(), &upload.id, 1, body(bytes))
            .await
        {
            found.push((expected, written));
        }
    }
    assert_eq!(found, [(5, 4), (5, 6)]);
}

#[tokio::test]
async fn deleting_a_folder_removes_the_uploads_into_its_subfolders() {
    let studio = Studio::open().await;
    let drive = drive(&studio);
    let outer = drive
        .create_folder(&account(), None, id("Kiln"))
        .await
        .unwrap();
    let inner = drive
        .create_folder(&account(), Some(&outer.id), id("Logs"))
        .await
        .unwrap();
    started(&drive, Some(inner.id.as_str())).await;
    let (elsewhere, part) = started(&drive, None).await;
    let before = studio.files();
    drive.delete(&account(), &outer.id).await.unwrap();
    let after = studio.files();
    let mut left = Vec::new();
    for table in ["drive_entries", "drive_uploads", "drive_upload_parts"] {
        left.push(studio.rows(table).await);
    }
    assert_eq!((before, after, left), (2, 1, vec![0, 1, 1]));
    drive
        .complete_upload(&account(), &elsewhere.id, vec![part])
        .await
        .unwrap();
}

#[tokio::test]
async fn a_file_copied_out_of_a_deleted_folder_is_kept() {
    let studio = Studio::open().await;
    let drive = drive(&studio);
    let folder = drive
        .create_folder(&account(), None, id("Kiln"))
        .await
        .unwrap();
    let (upload, part) = started(&drive, Some(folder.id.as_str())).await;
    let file = drive
        .complete_upload(&account(), &upload.id, vec![part])
        .await
        .unwrap();
    let copy = drive
        .copy(&account(), &file.id, None, Some(id("kept.txt")))
        .await
        .unwrap();
    drive.delete(&account(), &folder.id).await.unwrap();
    let kept = (studio.rows("drive_files").await, studio.files());
    drive.delete(&account(), &copy.id).await.unwrap();
    let gone = (studio.rows("drive_files").await, studio.files());
    assert_eq!((kept, gone), ((1, 1), (0, 0)));
}

#[tokio::test]
async fn purging_a_drive_removes_its_files_and_the_parts_of_its_uploads() {
    let studio = Studio::open().await;
    let drive = drive(&studio);
    let (finished, part) = started(&drive, None).await;
    drive
        .complete_upload(&account(), &finished.id, vec![part])
        .await
        .unwrap();
    started(&drive, None).await;
    let before = studio.files();
    drive.purge(&account()).await.unwrap();
    let mut left = Vec::new();
    for table in ["drive_entries", "drive_files", "drive_uploads"] {
        left.push(studio.rows(table).await);
    }
    assert_eq!((before, studio.files(), left), (2, 0, vec![0, 0, 0]));
}
