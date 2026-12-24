use metis_gateway_contract::contacts::{LabeledEmail, Name};

use super::*;
use metis_gateway_contract::search::parse_search;

use crate::test_store::{TestStore, account, id};

fn card() -> ContactCard {
    ContactCard {
        name: Name {
            display: "Odile Marchetti".to_owned(),
            given: None,
            middle: None,
            family: None,
            prefix: None,
            suffix: None,
        },
        nickname: None,
        organization: None,
        department: None,
        title: None,
        emails: vec![LabeledEmail {
            label: None,
            address: id("Odile.Marchetti@lanternworks.net"),
            primary: true,
        }],
        phones: Vec::new(),
        addresses: Vec::new(),
        urls: Vec::new(),
        birthday: None,
        notes: None,
        groups: Vec::new(),
    }
}

#[tokio::test]
async fn an_address_is_looked_up_in_any_case() {
    let test_store = TestStore::open().await;
    let store = StoredContacts::new(test_store.sql.clone(), test_store.platform.clone());
    let contact = store.create(&account(), card()).await.unwrap();
    let wanted = LookupEmails::try_from(vec![id("odile.MARCHETTI@lanternworks.net")]).unwrap();
    assert_eq!(
        store.lookup(&account(), &wanted).await.unwrap(),
        vec![contact]
    );
}

fn named(groups: &[&Group]) -> ContactCard {
    ContactCard {
        groups: groups.iter().map(|group| group.id.clone()).collect(),
        ..card()
    }
}

#[tokio::test]
async fn a_deleted_group_leaves_its_contacts_which_change() {
    let test_store = TestStore::open().await;
    let store = StoredContacts::new(test_store.sql.clone(), test_store.platform.clone());
    let crew = store
        .create_group(&account(), id("Kiln crew"))
        .await
        .unwrap();
    let guild = store.create_group(&account(), id("Guild")).await.unwrap();
    let both = store
        .create(&account(), named(&[&crew, &guild]))
        .await
        .unwrap();
    let other = store.create(&account(), named(&[&guild])).await.unwrap();
    let left = store.delete_group(&account(), &crew.id).await.unwrap();
    let stored = store.get(&account(), &both.id).await.unwrap();
    let mut found = Vec::new();
    for group in [&crew, &guild] {
        let query = parse_search(&format!("group:{}", group.id), id("Europe/Lisbon")).unwrap();
        let page = store
            .search(&account(), query, None, Limit::default())
            .await
            .unwrap();
        found.push(page.items.len());
    }
    assert_eq!(
        (
            left,
            stored.card.groups,
            stored.etag == both.etag,
            store.get(&account(), &other.id).await.unwrap(),
            found,
            store.groups(&account()).await.unwrap(),
        ),
        (
            vec![both.id],
            vec![guild.id.clone()],
            false,
            other,
            vec![0, 2],
            vec![guild],
        )
    );
}

#[tokio::test]
async fn two_groups_of_one_account_cannot_share_a_name() {
    let test_store = TestStore::open().await;
    let store = StoredContacts::new(test_store.sql.clone(), test_store.platform.clone());
    let crew = store
        .create_group(&account(), id("Kiln crew"))
        .await
        .unwrap();
    let guild = store.create_group(&account(), id("Guild")).await.unwrap();
    let foreign = store
        .create_group(&id("account-bo.tanaka"), id("Guild"))
        .await;
    let again = store.create_group(&account(), id("Guild")).await;
    let taken = store.rename_group(&account(), &crew.id, id("Guild")).await;
    let renamed = store
        .rename_group(&account(), &guild.id, id("Potters"))
        .await;
    assert!(foreign.is_ok());
    assert!(matches!(again, Err(ContactsError::GroupNameTaken)));
    assert!(matches!(taken, Err(ContactsError::GroupNameTaken)));
    assert_eq!(renamed.unwrap().name, id("Potters"));
}

#[tokio::test]
async fn a_group_of_another_account_cannot_be_changed() {
    let test_store = TestStore::open().await;
    let store = StoredContacts::new(test_store.sql.clone(), test_store.platform.clone());
    let crew = store
        .create_group(&account(), id("Kiln crew"))
        .await
        .unwrap();
    let bo = id("account-bo.tanaka");
    let renamed = store.rename_group(&bo, &crew.id, id("Mine")).await;
    let deleted = store.delete_group(&bo, &crew.id).await;
    assert!(matches!(renamed, Err(ContactsError::GroupNotFound)));
    assert!(matches!(deleted, Err(ContactsError::GroupNotFound)));
    assert_eq!(store.groups(&account()).await.unwrap(), vec![crew]);
}
