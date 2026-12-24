use metis_gateway_contract::address::Mailbox;
use metis_gateway_contract::id::MessageId;
use metis_gateway_contract::mail::Folder;

use super::*;

fn row() -> Row {
    Row::new(vec![
        Value::from("archive"),
        Value::Null,
        Value::from(r#"{"address":"ana@kilnworks.test","name":"Ana Rivas"}"#),
        Value::from("attic"),
        Value::from("{}"),
    ])
}

#[test]
fn an_empty_column_reads_as_no_value() {
    assert_eq!(
        (
            row().optional_parsed::<MessageId>(1).unwrap(),
            row().optional_json::<Mailbox>(1).unwrap(),
        ),
        (None, None)
    );
}

#[test]
fn a_column_reads_as_the_type_it_holds() {
    let mailbox: Mailbox = row().json(2).unwrap();
    assert_eq!(
        (
            row().parsed::<Folder>(0).unwrap(),
            mailbox.address.as_str(),
            mailbox.name.unwrap().as_str(),
        ),
        (Folder::Archive, "ana@kilnworks.test", "Ana Rivas")
    );
}

#[test]
fn a_column_that_cannot_be_read_is_named_with_its_type() {
    let folder = row().parsed::<Folder>(3).unwrap_err().to_string();
    let mailbox = row().json::<Mailbox>(4).unwrap_err().to_string();
    assert_eq!(
        (folder.as_str(), mailbox.as_str()),
        (
            "column 3 does not hold metis_gateway_contract::mail::Folder",
            "column 4 does not hold metis_gateway_contract::address::Mailbox",
        )
    );
}
