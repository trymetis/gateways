use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures_executor::block_on;
use jiff::{SignedDuration, Timestamp};
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId, Saved, SentPart, Stored,
};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::Body;
use metis_gateway_contract::drive::{
    DownloadTarget, Drive, DriveError, Entry, EntryUpdate, NewUpload, Transfer, Upload,
    UploadTarget,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EntryId};
use metis_gateway_contract::page::Limit;
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::parse_search;
use metis_gateway_db::Sql;

use super::{DriveStoreError, StoredDrive, arrived, transfer};
use crate::settings::DriveSettings;
use crate::test_store::{TestStore, account, body, id};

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

fn arrival(held: Held) -> Result<(), DriveError> {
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
        Err(DriveError::UploadIncomplete)
    ));
}

#[test]
fn an_upload_of_another_size_than_declared_is_incomplete() {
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

fn drive(test_store: &TestStore) -> StoredDrive {
    limited(test_store, None)
}

fn limited(test_store: &TestStore, max_bytes: Option<u64>) -> StoredDrive {
    over(test_store.sql.clone(), test_store, max_bytes)
}

fn over(sql: Sql, test_store: &TestStore, max_bytes: Option<u64>) -> StoredDrive {
    StoredDrive::new(
        sql,
        test_store.blobs.clone(),
        test_store.platform.clone(),
        DriveSettings {
            max_bytes,
            ..DriveSettings::from_vars(&std::collections::HashMap::new()).unwrap()
        },
    )
    .unwrap()
}

async fn started(drive: &StoredDrive, parent: Option<&str>) -> Upload {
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
    drive
        .write_part(&account(), &upload.id, 1, body(b"glaze"))
        .await
        .unwrap();
    upload
}

async fn uploaded(drive: &StoredDrive, parent: Option<&str>) -> Entry {
    let upload = started(drive, parent).await;
    drive.complete_upload(&account(), &upload.id).await.unwrap()
}

async fn folder(drive: &StoredDrive, parent: Option<&EntryId>, name: &str) -> EntryId {
    let made = drive.create_folder(&account(), parent, id(name)).await;
    made.unwrap().id
}

async fn listed(drive: &StoredDrive, parent: Option<&EntryId>) -> Vec<String> {
    let page = drive.list(&account(), parent, None, Limit::default()).await;
    let entries = page.unwrap().items.into_iter();
    entries.map(|entry| entry.name.to_string()).collect()
}

async fn trashed(drive: &StoredDrive) -> Vec<String> {
    let page = drive.trashed(&account(), None, Limit::default()).await;
    let entries = page.unwrap().items.into_iter();
    entries.map(|entry| entry.name.to_string()).collect()
}

const fn back() -> EntryUpdate {
    EntryUpdate {
        name: None,
        parent: Edit::Keep,
    }
}

#[tokio::test]
async fn an_upload_into_a_folder_deleted_meanwhile_is_refused() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let folder = drive
        .create_folder(&account(), None, id("Kiln"))
        .await
        .unwrap();
    let upload = started(&drive, Some(folder.id.as_str())).await;
    drive.delete(&account(), &folder.id).await.unwrap();
    assert!(matches!(
        drive.complete_upload(&account(), &upload.id).await,
        Err(DriveError::UploadNotFound)
    ));
}

#[tokio::test]
async fn an_upload_whose_name_is_taken_is_numbered() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let mut names = Vec::new();
    for _ in 0..3 {
        names.push(uploaded(&drive, None).await.name.to_string());
    }
    assert_eq!(
        names,
        ["firing-log.txt", "firing-log (1).txt", "firing-log (2).txt"]
    );
    assert_eq!(listed(&drive, None).await.len(), 3);
}

#[tokio::test]
async fn an_upload_is_completed_once() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let upload = started(&drive, None).await;
    let account = account();
    let complete = || drive.complete_upload(&account, &upload.id);
    let (one, other) = tokio::join!(complete(), complete());
    assert_ne!(one.is_ok(), other.is_ok());
    assert_eq!(test_store.rows("drive_entries").await, 1);
}

#[tokio::test]
async fn a_part_of_another_size_than_declared_names_both_sizes() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let upload = started(&drive, None).await;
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
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let outer = drive
        .create_folder(&account(), None, id("Kiln"))
        .await
        .unwrap();
    let inner = drive
        .create_folder(&account(), Some(&outer.id), id("Logs"))
        .await
        .unwrap();
    started(&drive, Some(inner.id.as_str())).await;
    let elsewhere = started(&drive, None).await;
    let before = test_store.files();
    drive.delete(&account(), &outer.id).await.unwrap();
    let after = test_store.files();
    let mut left = Vec::new();
    for table in ["drive_entries", "drive_uploads", "drive_upload_parts"] {
        left.push(test_store.rows(table).await);
    }
    assert_eq!((before, after, left), (2, 1, vec![0, 1, 1]));
    drive
        .complete_upload(&account(), &elsewhere.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_file_copied_out_of_a_deleted_folder_is_kept() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let folder = drive
        .create_folder(&account(), None, id("Kiln"))
        .await
        .unwrap();
    let upload = started(&drive, Some(folder.id.as_str())).await;
    let file = drive.complete_upload(&account(), &upload.id).await.unwrap();
    let copy = drive
        .copy(&account(), &file.id, None, Some(id("kept.txt")))
        .await
        .unwrap();
    drive.delete(&account(), &folder.id).await.unwrap();
    let kept = (test_store.rows("drive_files").await, test_store.files());
    drive.delete(&account(), &copy.id).await.unwrap();
    let gone = (test_store.rows("drive_files").await, test_store.files());
    assert_eq!((kept, gone), ((1, 1), (0, 0)));
}

#[tokio::test]
async fn purging_a_drive_removes_its_files_and_the_parts_of_its_uploads() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let finished = started(&drive, None).await;
    drive
        .complete_upload(&account(), &finished.id)
        .await
        .unwrap();
    started(&drive, None).await;
    let before = test_store.files();
    drive.purge(&account()).await.unwrap();
    let mut left = Vec::new();
    for table in ["drive_entries", "drive_files", "drive_uploads"] {
        left.push(test_store.rows(table).await);
    }
    assert_eq!((before, test_store.files(), left), (2, 0, vec![0, 0, 0]));
}

#[tokio::test]
async fn a_folder_goes_to_the_trash_and_comes_back_with_all_it_held() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let logs = folder(&drive, Some(&kiln), "Logs").await;
    let file = uploaded(&drive, Some(logs.as_str())).await;
    started(&drive, Some(logs.as_str())).await;
    let used = drive.quota(&account()).await.unwrap().used;
    let gone = drive.trash(&account(), &kiln).await.unwrap();
    let query = || parse_search("firing", id("Europe/Lisbon")).unwrap();
    let search = async || {
        drive
            .search(&account(), query(), None, Limit::default())
            .await
            .unwrap()
            .items
            .len()
    };
    let hidden = (listed(&drive, None).await, search().await);
    let inside = drive.get(&account(), &file.id).await.unwrap();
    assert!(gone.trashed_at.is_some());
    assert_eq!(
        (
            hidden,
            trashed(&drive).await,
            listed(&drive, Some(&logs)).await
        ),
        (
            (Vec::new(), 0),
            vec!["Kiln".to_owned()],
            vec!["firing-log.txt".to_owned()]
        )
    );
    assert_eq!(
        (inside.trashed_at, inside.parent.as_ref()),
        (gone.trashed_at, Some(&logs))
    );
    assert_eq!(
        (
            drive.quota(&account()).await.unwrap().used,
            test_store.rows("drive_uploads").await,
            test_store.files()
        ),
        (used, 0, 1)
    );
    let restored = drive.restore(&account(), &kiln, back()).await.unwrap();
    assert_eq!(
        (restored.entry.trashed_at, restored.folders, search().await),
        (None, Vec::new(), 1)
    );
    assert_eq!(drive.get(&account(), &file.id).await.unwrap(), file);
    assert_eq!(trashed(&drive).await, Vec::<String>::new());
}

#[tokio::test]
async fn nothing_in_the_trash_can_be_changed_or_filled() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let logs = folder(&drive, Some(&kiln), "Logs").await;
    let shelf = folder(&drive, None, "Shelf").await;
    drive.trash(&account(), &kiln).await.unwrap();
    let into = |parent: &EntryId| EntryUpdate {
        name: None,
        parent: Edit::Set(parent.clone()),
    };
    let renamed = EntryUpdate {
        name: Some(id("Oven")),
        parent: Edit::Keep,
    };
    let upload = NewUpload {
        parent: Some(logs.clone()),
        name: id("firing-log.txt"),
        size: 5,
        media_type: id("text/plain"),
    };
    let account = account();
    for refused in [
        drive.update(&account, &logs, renamed).await.map(drop),
        drive.update(&account, &kiln, into(&shelf)).await.map(drop),
        drive.update(&account, &shelf, into(&logs)).await.map(drop),
        drive.copy(&account, &logs, None, None).await.map(drop),
        drive
            .copy(&account, &shelf, Some(&kiln), None)
            .await
            .map(drop),
        drive
            .create_folder(&account, Some(&logs), id("Old"))
            .await
            .map(drop),
        drive.start_upload(&account, upload).await.map(drop),
        drive.restore(&account, &logs, into(&kiln)).await.map(drop),
    ] {
        assert!(matches!(refused, Err(DriveError::Trashed)), "{refused:?}");
    }
}

#[tokio::test]
async fn trashing_or_restoring_twice_changes_nothing() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let logs = folder(&drive, Some(&kiln), "Logs").await;
    let first = drive.trash(&account(), &logs).await.unwrap();
    let again = drive.trash(&account(), &logs).await.unwrap();
    assert_eq!(first, again);
    for _ in 0..2 {
        let restored = drive.restore(&account(), &logs, back()).await.unwrap();
        assert_eq!(restored.entry.parent.as_ref(), Some(&kiln));
        assert_eq!(restored.folders, []);
    }
}

#[tokio::test]
async fn a_trashed_name_is_free_and_a_restored_one_is_numbered() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let mut gone = Vec::new();
    for _ in 0..3 {
        let file = uploaded(&drive, Some(kiln.as_str())).await;
        assert_eq!(file.name, id("firing-log.txt"));
        drive.trash(&account(), &file.id).await.unwrap();
        gone.push(file.id);
    }
    for file in &gone {
        drive.restore(&account(), file, back()).await.unwrap();
    }
    assert_eq!(
        listed(&drive, Some(&kiln)).await,
        ["firing-log (1).txt", "firing-log (2).txt", "firing-log.txt"]
    );
}

#[tokio::test]
async fn an_entry_goes_back_to_its_folder_wherever_that_is() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let shelf = folder(&drive, None, "Shelf").await;
    let file = uploaded(&drive, Some(kiln.as_str())).await;
    drive.trash(&account(), &file.id).await.unwrap();
    let moved = EntryUpdate {
        name: Some(id("Oven")),
        parent: Edit::Set(shelf),
    };
    drive.update(&account(), &kiln, moved).await.unwrap();
    let restored = drive.restore(&account(), &file.id, back()).await.unwrap();
    assert_eq!(restored.entry, file);
}

#[tokio::test]
async fn a_missing_folder_is_made_again_once() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let logs = folder(&drive, Some(&kiln), "Logs").await;
    let alone = uploaded(&drive, Some(logs.as_str())).await;
    drive.trash(&account(), &alone.id).await.unwrap();
    let inside = uploaded(&drive, Some(logs.as_str())).await;
    drive.trash(&account(), &kiln).await.unwrap();
    let first = drive.restore(&account(), &inside.id, back()).await.unwrap();
    let made: Vec<&str> = first
        .folders
        .iter()
        .map(|folder| folder.name.as_str())
        .collect();
    assert_eq!(made, ["Kiln", "Logs"]);
    assert_eq!(first.folders[1].parent.as_ref(), Some(&first.folders[0].id));
    assert_eq!(first.entry.parent.as_ref(), Some(&first.folders[1].id));
    drive.delete(&account(), &kiln).await.unwrap();
    let second = drive.restore(&account(), &alone.id, back()).await.unwrap();
    assert_eq!(
        (second.folders, second.entry.parent, second.entry.name),
        (Vec::new(), first.entry.parent, id("firing-log (1).txt"))
    );
}

#[tokio::test]
async fn a_folder_made_again_steps_round_a_file_with_its_name() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let logs = folder(&drive, None, "firing-log.txt").await;
    let file = uploaded(&drive, Some(logs.as_str())).await;
    drive.trash(&account(), &file.id).await.unwrap();
    drive.delete(&account(), &logs).await.unwrap();
    uploaded(&drive, None).await;
    drive.restore(&account(), &file.id, back()).await.unwrap();
    assert_eq!(
        listed(&drive, None).await,
        ["firing-log.txt", "firing-log.txt (1)"]
    );
}

#[tokio::test]
async fn an_entry_is_restored_where_and_as_it_is_asked() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let shelf = folder(&drive, None, "Shelf").await;
    let file = uploaded(&drive, Some(kiln.as_str())).await;
    for (parent, wanted) in [(Edit::Clear, None), (Edit::Set(shelf.clone()), Some(shelf))] {
        drive.trash(&account(), &file.id).await.unwrap();
        let place = EntryUpdate {
            name: Some(id("log.txt")),
            parent,
        };
        let restored = drive.restore(&account(), &file.id, place).await.unwrap();
        assert_eq!(
            (restored.entry.name, restored.entry.parent),
            (id("log.txt"), wanted)
        );
    }
}

#[tokio::test]
async fn emptying_the_trash_leaves_the_drive_as_it_is() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let file = uploaded(&drive, Some(kiln.as_str())).await;
    let copy = drive
        .copy(&account(), &file.id, None, Some(id("kept.txt")))
        .await
        .unwrap();
    uploaded(&drive, Some(kiln.as_str())).await;
    drive.trash(&account(), &kiln).await.unwrap();
    for number in 0..120 {
        let folder = folder(&drive, None, &format!("Shelf {number}")).await;
        drive.trash(&account(), &folder).await.unwrap();
    }
    drive.empty_trash(&account(), None).await.unwrap();
    assert_eq!(
        (
            trashed(&drive).await,
            test_store.rows("drive_entries").await,
            test_store.rows("drive_files").await,
            test_store.files()
        ),
        (Vec::new(), 1, 1, 1)
    );
    drive.read(&account(), &copy.id).await.unwrap();
}

#[tokio::test]
async fn the_trash_is_listed_page_by_page_newest_first() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    for name in ["Kiln", "Shelf", "Glazes", "Tiles", "Logs"] {
        let made = folder(&drive, None, name).await;
        drive.trash(&account(), &made).await.unwrap();
    }
    let mut found = Vec::new();
    let mut cursor = None;
    loop {
        let limit = Limit::try_from(2).unwrap();
        let page = drive.trashed(&account(), cursor, limit).await.unwrap();
        found.extend(page.items.into_iter().map(|entry| entry.name.to_string()));
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(found, ["Logs", "Tiles", "Glazes", "Shelf", "Kiln"]);
}

#[tokio::test]
async fn a_drive_fills_to_its_limit_and_no_further() {
    let test_store = TestStore::open().await;
    let drive = limited(&test_store, Some(12));
    let kept = uploaded(&drive, None).await;
    let gone = uploaded(&drive, None).await;
    let next = |size| NewUpload {
        parent: None,
        name: id("glaze.txt"),
        size,
        media_type: id("text/plain"),
    };
    let account = account();
    let start = async |size| drive.start_upload(&account, next(size)).await.map(drop);
    let copy = drive.copy(&account, &kept.id, None, Some(id("copy.txt")));
    copy.await.unwrap();
    let full = start(3).await;
    drive.trash(&account, &gone.id).await.unwrap();
    let with_trash = start(3).await;
    assert!(start(2).await.is_ok());
    drive.empty_trash(&account, None).await.unwrap();
    assert!(start(7).await.is_ok());
    for refused in [full, with_trash, start(8).await] {
        assert!(matches!(refused, Err(DriveError::QuotaExceeded)));
    }
    let quota = drive.quota(&account).await.unwrap();
    assert_eq!((quota.used, quota.total), (5, Some(12)));
}

#[tokio::test]
async fn an_upload_that_no_longer_fits_completes_once_there_is_room() {
    let test_store = TestStore::open().await;
    let drive = limited(&test_store, Some(9));
    let late = started(&drive, None).await;
    let first = uploaded(&drive, None).await;
    let refused = drive.complete_upload(&account(), &late.id).await;
    drive.delete(&account(), &first.id).await.unwrap();
    let completed = drive.complete_upload(&account(), &late.id).await;
    assert!(matches!(refused, Err(DriveError::QuotaExceeded)));
    assert_eq!(completed.unwrap().size, Some(5));
}

#[tokio::test]
async fn uploads_completed_at_once_cannot_pass_the_limit_together() {
    let test_store = TestStore::open().await;
    let drive = limited(&test_store, Some(12));
    let mut uploads = Vec::new();
    for _ in 0..6 {
        uploads.push(started(&drive, None).await);
    }
    let account = account();
    let finished = futures_util::future::join_all(uploads.into_iter().map(|upload| {
        let (drive, account) = (&drive, &account);
        async move { drive.complete_upload(account, &upload.id).await }
    }))
    .await;
    let stored = finished.iter().filter(|done| done.is_ok()).count();
    assert_eq!((stored, test_store.rows("drive_files").await), (2, 2));
    for refused in finished.into_iter().filter_map(Result::err) {
        assert!(matches!(refused, DriveError::QuotaExceeded), "{refused:?}");
    }
}

#[tokio::test]
async fn only_trash_older_than_a_time_is_emptied_when_one_is_given() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    for (name, at) in [
        ("Old", "2026-02-01T12:00:00Z"),
        ("Edge", "2026-02-02T12:00:00Z"),
        ("New", "2026-02-03T12:00:00Z"),
    ] {
        let made = folder(&drive, None, name).await;
        folder(&drive, Some(&made), "Logs").await;
        let sql = test_store.sql.drive();
        sql.trash(&account(), &made, at.parse().unwrap())
            .await
            .unwrap();
    }
    let before = "2026-02-02T12:00:00Z".parse().unwrap();
    drive.empty_trash(&account(), Some(before)).await.unwrap();
    assert_eq!(trashed(&drive).await, ["New", "Edge"]);
    assert_eq!(test_store.rows("drive_entries").await, 4);
}

async fn two_trashed(drive: &StoredDrive) -> [(EntryId, EntryId); 2] {
    let mut made = Vec::new();
    for name in ["Kiln", "Shelf"] {
        let folder = folder(drive, None, name).await;
        let file = uploaded(drive, Some(folder.as_str())).await;
        drive.trash(&account(), &folder).await.unwrap();
        made.push((folder, file.id));
    }
    made.try_into().unwrap()
}

#[tokio::test]
async fn a_folder_taken_out_as_the_trash_is_emptied_is_kept_whole() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let [(kiln, log), (shelf, _)] = two_trashed(&drive).await;
    let meddled = over(
        test_store.interrupted(&format!(
            "UPDATE drive_entries SET trashed_at = NULL WHERE id IN ('{kiln}', '{log}')"
        )),
        &test_store,
        None,
    );
    meddled.empty_trash(&account(), None).await.unwrap();
    assert!(drive.read(&account(), &log).await.is_ok());
    assert!(drive.get(&account(), &shelf).await.is_err());
    assert_eq!(
        (test_store.rows("drive_files").await, test_store.files()),
        (1, 1)
    );
}

#[tokio::test]
async fn an_entry_deleted_as_it_is_restored_is_not_found() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    drive.trash(&account(), &kiln).await.unwrap();
    let meddled = over(
        test_store.interrupted("DELETE FROM drive_entries"),
        &test_store,
        None,
    );
    let restored = meddled.restore(&account(), &kiln, back()).await;
    assert!(matches!(restored, Err(DriveError::NotFound)));
}

#[tokio::test]
async fn a_cancelled_upload_leaves_nothing_behind() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let upload = started(&drive, None).await;
    drive.cancel_upload(&account(), &upload.id).await.unwrap();
    let mut left = Vec::new();
    for table in ["drive_entries", "drive_uploads", "drive_upload_parts"] {
        left.push(test_store.rows(table).await);
    }
    assert_eq!((left, test_store.files()), (vec![0, 0, 0], 0));
    let completed = drive.complete_upload(&account(), &upload.id).await;
    assert!(matches!(completed, Err(DriveError::UploadNotFound)));
}

#[tokio::test]
async fn cancelling_a_completed_upload_keeps_its_file() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let upload = started(&drive, None).await;
    drive.complete_upload(&account(), &upload.id).await.unwrap();
    let cancelled = drive.cancel_upload(&account(), &upload.id).await;
    assert!(matches!(cancelled, Err(DriveError::UploadNotFound)));
    assert_eq!(
        (test_store.rows("drive_entries").await, test_store.files()),
        (1, 1)
    );
}

#[tokio::test]
async fn an_upload_cancelled_while_it_completes_never_leaves_a_file_without_bytes() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let upload = started(&drive, None).await;
    let account = account();
    let (completed, cancelled) = tokio::join!(
        drive.complete_upload(&account, &upload.id),
        drive.cancel_upload(&account, &upload.id),
    );
    let files = usize::from(completed.is_ok());
    assert_ne!(completed.is_ok(), cancelled.is_ok());
    assert_eq!(
        (listed(&drive, None).await.len(), test_store.files()),
        (files, files)
    );
}

#[tokio::test]
async fn only_uploads_started_before_the_time_given_are_cancelled() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    started(&drive, None).await;
    let started_at = test_store.platform.now();
    let mut left = Vec::new();
    for later in [0, 1] {
        let before = started_at + SignedDuration::from_micros(later);
        drive
            .cancel_uploads_before(&account(), before)
            .await
            .unwrap();
        left.push((test_store.rows("drive_uploads").await, test_store.files()));
    }
    assert_eq!(left, [(1, 1), (0, 0)]);
}

#[tokio::test]
async fn an_upload_that_completes_as_its_folder_is_trashed_keeps_its_bytes() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let upload = started(&drive, Some(kiln.as_str())).await;
    started(&drive, Some(kiln.as_str())).await;
    let uploader = drive.clone();
    let meddled = over(
        test_store.interrupted_by(async move {
            uploader
                .complete_upload(&account(), &upload.id)
                .await
                .unwrap();
        }),
        &test_store,
        None,
    );
    meddled.trash(&account(), &kiln).await.unwrap();
    assert_eq!(
        (test_store.rows("drive_uploads").await, test_store.files()),
        (0, 1)
    );
    drive.restore(&account(), &kiln, back()).await.unwrap();
    let held = drive
        .list(&account(), Some(&kiln), None, Limit::default())
        .await
        .unwrap();
    let [log] = held.items.try_into().unwrap();
    assert!(drive.read(&account(), &log.id).await.is_ok());
}

#[tokio::test]
async fn a_trashed_entry_names_the_folder_it_was_in() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let kiln = folder(&drive, None, "Kiln").await;
    let logs = folder(&drive, Some(&kiln), "Logs").await;
    let file = uploaded(&drive, Some(logs.as_str())).await;
    let answered = drive.trash(&account(), &logs).await.unwrap();
    let page = drive.trashed(&account(), None, Limit::default()).await;
    let [listed] = page.unwrap().items.try_into().unwrap();
    let inside = drive.get(&account(), &file.id).await.unwrap();
    assert_eq!(
        [
            answered.trashed_from,
            listed.trashed_from,
            inside.trashed_from,
        ],
        [Some(kiln.clone()), Some(kiln.clone()), None]
    );
    let restored = drive.restore(&account(), &logs, back()).await.unwrap();
    assert_eq!(
        (restored.entry.parent, restored.entry.trashed_from),
        (Some(kiln), None)
    );
}

struct Linked(Arc<dyn BlobStore>);

#[async_trait]
impl BlobStore for Linked {
    fn can_presign(&self) -> bool {
        true
    }

    fn limits(&self) -> Limits {
        self.0.limits()
    }

    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError> {
        self.0.put(key, body, size).await
    }

    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError> {
        self.0.get(key).await
    }

    async fn delete(&self, keys: &[BlobKey]) -> Result<(), BlobError> {
        self.0.delete(keys).await
    }

    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError> {
        self.0.start_parts(key).await
    }

    async fn put_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        body: Body,
        size: u64,
    ) -> Result<String, BlobError> {
        self.0.put_part(key, parts, number, body, size).await
    }

    async fn sent_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        now: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError> {
        self.0.sent_parts(key, parts, now).await
    }

    async fn complete_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        completed: &[CompletedPart],
    ) -> Result<(), BlobError> {
        self.0.complete_parts(key, parts, completed).await
    }

    async fn abort_parts(&self, key: &BlobKey, parts: &PartsId) -> Result<(), BlobError> {
        self.0.abort_parts(key, parts).await
    }

    fn presign_get(
        &self,
        _: &BlobKey,
        saved: &Saved,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<String, BlobError> {
        Ok(format!("{} as {}", saved.disposition, saved.media_type))
    }

    fn presign_part(
        &self,
        key: &BlobKey,
        _: &PartsId,
        _: u32,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<String, BlobError> {
        Ok(key.as_str().to_owned())
    }
}

#[tokio::test]
async fn parts_sent_by_link_are_found_when_the_upload_is_completed() {
    let test_store = TestStore::open().await;
    let blobs: Arc<dyn BlobStore> = Arc::new(Linked(test_store.blobs.clone()));
    let drive = StoredDrive::new(
        test_store.sql.clone(),
        blobs.clone(),
        test_store.platform.clone(),
        DriveSettings {
            part_size: 3,
            ..DriveSettings::from_vars(&std::collections::HashMap::new()).unwrap()
        },
    )
    .unwrap();
    let upload = NewUpload {
        parent: None,
        name: id("firing-log.txt"),
        size: 5,
        media_type: id("text/plain"),
    };
    let upload = drive.start_upload(&account(), upload).await.unwrap();
    let UploadTarget::Parts { parts, .. } = upload.target else {
        panic!("{:?}", upload.target);
    };
    let key = BlobKey::try_from(parts[0].url.clone()).unwrap();
    let parts_id = PartsId::new(key.as_str().to_owned());
    let complete = || async { drive.complete_upload(&account(), &upload.id).await };
    let mut refused = Vec::new();
    for (number, bytes) in [(2, &b"ze"[..]), (1, b"gl"), (1, b"gla")] {
        refused.push(matches!(
            complete().await,
            Err(DriveError::UploadIncomplete)
        ));
        let size = u64::try_from(bytes.len()).unwrap();
        blobs
            .put_part(&key, &parts_id, number, body(bytes), size)
            .await
            .unwrap();
    }
    let entry = complete().await.unwrap();
    assert_eq!((refused, entry.size), (vec![true, true, true], Some(5)));
    assert_eq!(blobs.get(&key).await.unwrap().size, 5);
    let link = drive.download(&account(), &entry.id).await.unwrap();
    let DownloadTarget::Link { url, .. } = link else {
        panic!("{link:?}");
    };
    assert_eq!(
        url,
        "attachment; filename=\"firing-log.txt\"; filename*=UTF-8''firing-log%2Etxt as text/plain"
    );
}

#[tokio::test]
async fn a_relayed_upload_is_completed_only_with_every_part() {
    let test_store = TestStore::open().await;
    let drive = drive(&test_store);
    let upload = NewUpload {
        parent: None,
        name: id("firing-log.txt"),
        size: 5,
        media_type: id("text/plain"),
    };
    let upload = drive.start_upload(&account(), upload).await.unwrap();
    let completed = drive.complete_upload(&account(), &upload.id).await;
    assert!(matches!(completed, Err(DriveError::UploadIncomplete)));
}
