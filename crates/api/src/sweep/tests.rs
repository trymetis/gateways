use bytes::Bytes;
use futures_executor::block_on;
use jiff::SignedDuration;
use metis_gateway_contract::drive::Drive;
use metis_gateway_contract::mail::{Folder, Placement};
use metis_gateway_contract::page::Limit;

use super::*;
use crate::fakes::{Fakes, at, gateway, id};

const RAW: &[u8] = b"From: odile@lanternworks.net\r\nSubject: Kiln schedule\r\n\r\nNoon.\r\n";

fn keeping(days: Option<i64>) -> (Arc<Gateway>, Fakes) {
    let (gateway, fakes) = gateway();
    let mut gateway = Arc::into_inner(gateway).unwrap();
    gateway.settings.trash_lifetime = days.map(|days| SignedDuration::from_hours(24 * days));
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
    let raw = Bytes::from_static(RAW);
    block_on(fakes.mail.store(account, raw, placement, None)).unwrap();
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
    let (gateway, fakes) = keeping(Some(30));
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
    for (days, left) in [(1, 1), (0, 0)] {
        let (gateway, fakes) = keeping(Some(days));
        let ana = fakes.accounts.add("ana.rivas", None, None);
        let kiln = block_on(fakes.drive.create_folder(&ana, None, id("Kiln"))).unwrap();
        block_on(fakes.drive.trash(&ana, &kiln.id)).unwrap();
        fakes.platform.advance(SignedDuration::from_secs(1));
        block_on(sweep(&gateway)).unwrap();
        let trash = block_on(fakes.drive.trashed(&ana, None, Limit::default())).unwrap();
        assert_eq!(trash.items.len(), left);
    }
}

#[test]
fn nothing_is_deleted_without_the_setting_or_for_a_deleted_account() {
    let (off, unset) = keeping(None);
    let ana = unset.accounts.add("ana.rivas", None, None);
    fill(&unset, &ana);
    block_on(sweep(&off)).unwrap();
    let (on, set) = keeping(Some(30));
    let bo = set.accounts.add("bo.tanaka", None, None);
    fill(&set, &bo);
    set.accounts.mark_deleted(&bo);
    block_on(sweep(&on)).unwrap();
    assert_eq!((unset.mail.count(&ana), set.mail.count(&bo)), (5, 5));
}
