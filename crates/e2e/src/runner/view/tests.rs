use serde_json::json;

use super::{find, items, string};

#[test]
fn a_nested_text_is_read_by_pointer() {
    assert_eq!(
        string(
            &json!({ "from": { "address": "ana@kilnworks.test" } }),
            "/from/address"
        )
        .unwrap(),
        "ana@kilnworks.test"
    );
}

#[test]
fn an_answer_without_items_is_refused() {
    assert!(items(&json!({ "next": null })).is_err());
}

#[test]
fn an_item_is_found_by_one_field() {
    let list = vec![json!({ "subject": "Kiln" }), json!({ "subject": "Glaze" })];
    assert_eq!(
        find(&list, "subject", "Glaze"),
        Some(&json!({ "subject": "Glaze" }))
    );
}
