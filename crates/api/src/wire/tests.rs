use metis_gateway_contract::change::{ChangeKind, ItemChange, LocatedKind};
use serde_json::json;

use super::*;
use crate::fakes::{at, id};

#[test]
fn a_moved_message_names_both_folders() {
    let change = Change::Mail(ItemChange {
        id: id("message-41"),
        kind: LocatedKind::Updated {
            location: Folder::Trash,
            previous: Folder::Archive,
        },
        at: at("2026-03-04T12:30:00Z"),
    });
    assert_eq!(
        serde_json::to_value(ChangeItem::from(&change)).unwrap(),
        json!({
            "id": "message-41",
            "kind": "updated",
            "at": "2026-03-04T12:30:00Z",
            "folder": "trash",
            "previousFolder": "archive",
        })
    );
}

#[test]
fn a_deleted_entry_names_its_last_parent_twice() {
    let change = Change::Drive(ItemChange {
        id: id("entry-7"),
        kind: LocatedKind::Deleted(Some(id("entry-2"))),
        at: at("2026-03-04T12:31:00Z"),
    });
    assert_eq!(
        serde_json::to_value(ChangeItem::from(&change)).unwrap(),
        json!({
            "id": "entry-7",
            "kind": "deleted",
            "at": "2026-03-04T12:31:00Z",
            "parent": "entry-2",
            "previousParent": "entry-2",
        })
    );
}

#[test]
fn a_contact_change_carries_no_location() {
    let change = Change::Contacts(ItemChange {
        id: id("contact-3"),
        kind: ChangeKind::Created,
        at: at("2026-03-04T12:32:00Z"),
    });
    assert_eq!(
        serde_json::to_value(ChangeItem::from(&change)).unwrap(),
        json!({"id": "contact-3", "kind": "created", "at": "2026-03-04T12:32:00Z"})
    );
}

#[test]
fn a_limit_over_the_maximum_is_refused() {
    assert_eq!(
        page_of(None, Some(500)).map(|_| ()).unwrap_err().status(),
        axum::http::StatusCode::BAD_REQUEST
    );
}
