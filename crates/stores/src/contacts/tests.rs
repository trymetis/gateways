use metis_gateway_contract::contacts::{LabeledEmail, Name};

use super::*;
use crate::studio::{Studio, account, id};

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
    let studio = Studio::open().await;
    let store = StoredContacts::new(studio.sql.clone(), studio.platform.clone());
    let contact = store.create(&account(), card()).await.unwrap();
    let wanted = LookupEmails::try_from(vec![id("odile.MARCHETTI@lanternworks.net")]).unwrap();
    assert_eq!(
        store.lookup(&account(), &wanted).await.unwrap(),
        vec![contact]
    );
}
