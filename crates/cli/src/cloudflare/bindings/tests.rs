use super::*;

fn existing() -> [Binding; 3] {
    [
        ("DRIVE_MAX_BYTES", "plain_text", Some("5120")),
        ("GATEWAY_TOKEN_KEY", "secret_text", None),
        ("DB", "d1", None),
    ]
    .map(|(name, kind, text)| Binding {
        name: name.to_owned(),
        kind: kind.to_owned(),
        text: text.map(str::to_owned),
    })
}

#[test]
fn what_is_not_given_again_is_inherited() {
    let database = json!({ "type": "d1", "name": "DB", "database_id": "kiln-db" });
    assert_eq!(
        over(&existing(), vec![database.clone()], None),
        [
            database,
            json!({ "type": "inherit", "name": "DRIVE_MAX_BYTES" }),
            json!({ "type": "inherit", "name": "GATEWAY_TOKEN_KEY" }),
        ]
    );
}

#[test]
fn a_cleared_setting_is_not_inherited() {
    let left = over(&existing(), Vec::new(), Some("DRIVE_MAX_BYTES"));
    assert_eq!(
        left,
        [
            json!({ "type": "inherit", "name": "GATEWAY_TOKEN_KEY" }),
            json!({ "type": "inherit", "name": "DB" }),
        ]
    );
}

#[test]
fn only_plain_settings_are_read_back() {
    let plain = HashMap::from([("DRIVE_MAX_BYTES".to_owned(), "5120".to_owned())]);
    assert_eq!(readable(&existing()), plain);
}
