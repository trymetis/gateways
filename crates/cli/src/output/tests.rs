use super::*;

fn accounts() -> [Value; 2] {
    [
        json!({ "name": "ana.rivas", "displayName": "Ana Rivas", "deleted": false }),
        json!({ "name": "bo", "displayName": null, "deleted": true }),
    ]
}

#[test]
fn a_table_lines_up_its_columns_under_readable_headings() {
    assert_eq!(
        table(&accounts(), ["name", "displayName", "deleted"]),
        "NAME       DISPLAY NAME  DELETED\n\
         ana.rivas  Ana Rivas     no\n\
         bo         -             yes"
    );
}

#[test]
fn an_empty_table_says_so() {
    assert_eq!(table(&Vec::<Value>::new(), ["name"]), "There are none.");
}

#[test]
fn a_record_shows_each_field_on_its_own_line() {
    let gateway =
        json!({ "domain": "kilnworks.test", "redirectUri": null, "resources": ["mail", "drive"] });
    assert_eq!(
        record(&gateway, ["domain", "redirectUri", "resources"]),
        "Domain        kilnworks.test\n\
         Redirect uri  -\n\
         Resources     mail, drive"
    );
}

#[test]
fn a_result_is_named_beside_the_version() {
    let read: Value =
        serde_json::from_str(&envelope(&json!({ "usage": { "mail": 5120 } }))).unwrap();
    assert_eq!(read, json!({ "version": 1, "usage": { "mail": 5120 } }));
}
