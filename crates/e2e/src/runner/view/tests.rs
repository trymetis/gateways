use serde_json::json;

use super::{find, items, path_within, string};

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

#[test]
fn a_link_is_read_below_the_path_its_gateway_is_served_from() {
    let below = |base: &str, link: &str| path_within(base, link).ok();
    assert_eq!(
        [
            below(
                "http://localhost:4566/lambda-url/b48d",
                "http://localhost:4566/lambda-url/b48d/calendar/mgl_7.ics"
            ),
            below(
                "https://gw.kilnworks.test",
                "https://gw.kilnworks.test/calendar/mgl_7.ics"
            ),
            below(
                "https://gw.kilnworks.test/gateway",
                "https://gw.kilnworks.test/calendar/mgl_7.ics"
            ),
        ],
        [
            Some("/calendar/mgl_7.ics".to_owned()),
            Some("/calendar/mgl_7.ics".to_owned()),
            None
        ]
    );
}
