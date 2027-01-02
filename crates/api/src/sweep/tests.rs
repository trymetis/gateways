use bytes::Bytes;
use futures_executor::block_on;
use jiff::SignedDuration;
use metis_gateway_contract::drive::Drive;
use metis_gateway_contract::mail::{Folder, MessageFile, NewAttachmentUpload, Placement};
use metis_gateway_contract::page::Limit;

use super::*;
use crate::fakes::{Fakes, at, body_of, gateway, id};
use crate::settings::EmptyTrashDays;

const RAW: &[u8] = b"From: odile@lanternworks.net\r\nSubject: Kiln schedule\r\n\r\nNoon.\r\n";

fn keeping(mail: Option<u16>, drive: Option<u16>) -> (Arc<Gateway>, Fakes) {
    let (gateway, fakes) = gateway();
    let mut gateway = Arc::into_inner(gateway).unwrap();
    gateway.settings.empty_trash_days = EmptyTrashDays {
        mail: mail.map(|days| days.try_into().unwrap()),
        drive: drive.map(|days| days.try_into().unwrap()),
    };
    (Arc::new(gateway), fakes)
}

fn put(fakes: &Fakes, account: &AccountId, folder: Folder, received_at: &str) {
    let placement = Placement {
        folder,
        read: false,
        starred: false,
        received_at: Some(at(received_at)),
        delivered_to: Vec::new(),
    };
    let file = MessageFile::parse(Bytes::from_static(RAW)).unwrap();
    block_on(fakes.mail.store(account, &file, placement, None)).unwrap();
}

fn fill(fakes: &Fakes, account: &AccountId) {
    for (folder, received_at) in [
        (Folder::Trash, "2026-02-01T12:00:00Z"),
        (Folder::Spam, "2026-02-02T11:59:59Z"),
        (Folder::Trash, "2026-02-02T12:00:00Z"),
        (Folder::Spam, "2026-03-04T11:00:00Z"),
        (Folder::Inbox, "2025-01-01T12:00:00Z"),
    ] {
        put(fakes, account, folder, received_at);
    }
}

#[test]
fn only_what_was_put_away_longer_ago_than_the_setting_is_deleted() {
    let (gateway, fakes) = keeping(Some(30), None);
    let ana = fakes.accounts.add("ana.rivas", None, None);
    fill(&fakes, &ana);
    block_on(sweep(&gateway)).unwrap();
    let left: Vec<_> = fakes
        .changes
        .all()
        .into_iter()
        .map(|change| match change {
            Change::Mail(change) => change.kind,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(fakes.mail.count(&ana), 3);
    assert_eq!(
        left,
        [
            LocatedKind::Deleted(Folder::Trash),
            LocatedKind::Deleted(Folder::Spam)
        ]
    );
}

#[test]
fn a_drives_old_trash_is_deleted_too() {
    for (hours, left) in [(24, 1), (25, 0)] {
        let (gateway, fakes) = keeping(None, Some(1));
        let ana = fakes.accounts.add("ana.rivas", None, None);
        let kiln = block_on(fakes.drive.create_folder(&ana, None, id("Kiln"))).unwrap();
        block_on(fakes.drive.trash(&ana, &kiln.id)).unwrap();
        fakes.platform.advance(SignedDuration::from_hours(hours));
        block_on(sweep(&gateway)).unwrap();
        let trash = block_on(fakes.drive.trashed(&ana, None, Limit::default())).unwrap();
        assert_eq!(trash.items.len(), left);
    }
}

#[test]
fn an_upload_left_unfinished_as_long_is_cancelled() {
    let mut left = Vec::new();
    for days in [Some(30), None] {
        let (gateway, fakes) = keeping(Some(1), days);
        let ana = fakes.accounts.add("ana.rivas", None, None);
        for (upload, started) in [
            ("upload-1", "2026-02-02T11:59:59Z"),
            ("upload-2", "2026-02-02T12:00:00Z"),
        ] {
            fakes.drive.begin(&ana, upload, at(started));
        }
        block_on(sweep(&gateway)).unwrap();
        left.push(fakes.drive.unfinished());
    }
    assert_eq!(left, [vec!["upload-2"], vec!["upload-1", "upload-2"]]);
}

#[test]
fn nothing_is_deleted_without_the_setting_or_for_a_deleted_account() {
    let (off, unset) = keeping(None, None);
    let ana = unset.accounts.add("ana.rivas", None, None);
    fill(&unset, &ana);
    block_on(sweep(&off)).unwrap();
    let (on, set) = keeping(Some(30), None);
    let bo = set.accounts.add("bo.tanaka", None, None);
    fill(&set, &bo);
    set.accounts.mark_deleted(&bo);
    block_on(sweep(&on)).unwrap();
    assert_eq!((unset.mail.count(&ana), set.mail.count(&bo)), (5, 5));
}

#[test]
fn mail_and_the_drive_each_keep_their_own_days() {
    let mut left = Vec::new();
    for (mail, drive) in [(Some(1), None), (None, Some(1)), (Some(60), Some(1))] {
        let (gateway, fakes) = keeping(mail, drive);
        let ana = fakes.accounts.add("ana.rivas", None, None);
        put(&fakes, &ana, Folder::Trash, "2026-02-01T12:00:00Z");
        fakes
            .drive
            .begin(&ana, "upload-1", at("2026-02-01T12:00:00Z"));
        block_on(sweep(&gateway)).unwrap();
        left.push((fakes.mail.count(&ana), fakes.drive.unfinished().len()));
    }
    assert_eq!(left, [(0, 1), (1, 0), (1, 0)]);
}

#[test]
fn an_upload_unused_for_a_day_is_deleted_whatever_the_settings_are() {
    let (gateway, fakes) = keeping(None, None);
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let note = NewAttachmentUpload {
        filename: id("clay.txt"),
        media_type: id("text/plain"),
        size: 5,
    };
    let upload = block_on(fakes.mail.start_upload(&ana, note)).unwrap().id;
    let deleted = || {
        block_on(
            fakes
                .mail
                .write_part(&ana, &upload, 1, body_of(Bytes::new())),
        )
        .is_err()
    };
    fakes.platform.advance(SignedDuration::from_hours(24));
    block_on(sweep(&gateway)).unwrap();
    let after_a_day = deleted();
    fakes.platform.advance(SignedDuration::from_secs(1));
    block_on(sweep(&gateway)).unwrap();
    assert_eq!((after_a_day, deleted()), (false, true));
}
