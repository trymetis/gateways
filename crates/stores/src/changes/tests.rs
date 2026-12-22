use metis_gateway_contract::change::{ItemChange, LocatedKind};

use super::*;
use crate::studio::{NOW, Studio, account, id};

fn moved(location: Folder, previous: Folder) -> Change {
    Change::Mail(ItemChange {
        id: id("message-9"),
        kind: LocatedKind::Updated { location, previous },
        at: NOW.parse().unwrap(),
    })
}

#[tokio::test]
async fn marking_a_trashed_message_read_keeps_the_folder_it_left() {
    let studio = Studio::open().await;
    let changes = StoredChanges::new(studio.sql.clone());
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
