use super::*;

#[test]
fn a_record_of_a_whole_domain_is_named_below_it() {
    let names = ["send", "resend._domainkey", "@", ""];
    assert_eq!(
        names.map(|name| whole(name, "kilnworks.test")),
        [
            "send.kilnworks.test",
            "resend._domainkey.kilnworks.test",
            "kilnworks.test",
            "kilnworks.test",
        ]
    );
}

#[test]
fn a_record_that_names_the_subdomain_already_is_not_named_twice() {
    let names = ["send.mail", "mail", "resend._domainkey.mail"];
    assert_eq!(
        names.map(|name| whole(name, "mail.kilnworks.test")),
        [
            "send.mail.kilnworks.test",
            "mail.kilnworks.test",
            "resend._domainkey.mail.kilnworks.test",
        ]
    );
}

#[test]
fn a_record_named_in_full_is_kept() {
    assert_eq!(
        whole("send.kilnworks.test", "kilnworks.test"),
        "send.kilnworks.test"
    );
}
