use metis_gateway_contract::change::{ItemChange, LocatedKind};

use super::*;
use crate::test_store::{NOW, TestStore, account, id};

fn moved(location: Folder, previous: Folder) -> Change {
    Change::Mail(ItemChange {
        id: id("message-9"),
        kind: LocatedKind::Updated { location, previous },
        at: NOW.parse().unwrap(),
    })
}

#[tokio::test]
async fn marking_a_trashed_message_read_keeps_the_folder_it_left() {
    let test_store = TestStore::open().await;
    let changes = StoredChanges::new(test_store.sql.clone());
    for change in [
        moved(Folder::Trash, Folder::Spam),
        moved(Folder::Spam, Folder::Trash),
        moved(Folder::Trash, Folder::Archive),
        moved(Folder::Trash, Folder::Trash),
    ] {
        changes.record(&account(), change).await.unwrap();
    }
    assert_eq!(
        changes
            .folder_before_trash(&account(), &id("message-9"))
            .await
            .unwrap(),
        Some(Folder::Archive)
    );
}

#[tokio::test]
async fn an_event_change_keeps_the_groups_it_names() {
    let test_store = TestStore::open().await;
    let changes = StoredChanges::new(test_store.sql.clone());
    let recorded = [
        LocatedKind::Created(id("family")),
        LocatedKind::Updated {
            location: id("work"),
            previous: id("family"),
        },
        LocatedKind::Deleted(id("work")),
    ]
    .map(|kind| {
        Change::Calendar(ItemChange {
            id: id("event-9"),
            kind,
            at: NOW.parse().unwrap(),
        })
    });
    for change in &recorded {
        changes.record(&account(), change.clone()).await.unwrap();
    }
    let page = changes
        .since(
            &account(),
            Resource::Calendar,
            "2026-03-01T00:00:00Z".parse().unwrap(),
            None,
            Limit::default(),
        )
        .await
        .unwrap();
    assert_eq!(page.items, recorded);
}
