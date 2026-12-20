use metis_gateway_contract::drive::Transfer;

use super::{DriveStoreError, transfer};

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
