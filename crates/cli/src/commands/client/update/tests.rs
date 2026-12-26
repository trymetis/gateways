use super::*;

const UNCHANGED: Change = Change {
    domain: None,
    remove_domain: false,
    redirect_uri: None,
    remove_redirect_uri: false,
    push: None,
};

#[test]
fn an_update_sends_only_what_changes() {
    let change = Change {
        domain: Some("kilnworks.test".parse().unwrap()),
        push: Some(false),
        ..UNCHANGED
    };
    assert_eq!(
        change.body(),
        json!({ "domain": "kilnworks.test", "push": false })
    );
}

#[test]
fn what_is_removed_is_sent_as_null() {
    let change = Change {
        remove_domain: true,
        remove_redirect_uri: true,
        ..UNCHANGED
    };
    assert_eq!(
        change.body(),
        json!({ "domain": null, "redirectUri": null })
    );
}
