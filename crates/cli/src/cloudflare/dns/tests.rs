use super::*;

fn record(kind: &str, content: &str) -> Record {
    Record {
        kind: kind.to_owned(),
        name: "kilnworks.test".to_owned(),
        content: content.to_owned(),
        priority: None,
    }
}

#[test]
fn a_record_is_recognised_through_quotes_case_and_a_final_dot() {
    let wanted = record("TXT", "v=DKIM1; p=glaze");
    let found = [record("TXT", "\"v=dkim1; p=glaze\"")];
    assert_eq!(standing(&wanted, &found), Standing::Present);
    let wanted = record("MX", "route1.mx.cloudflare.net.");
    let found = [record("MX", "route1.mx.cloudflare.net")];
    assert_eq!(standing(&wanted, &found), Standing::Present);
}

#[test]
fn a_second_sender_policy_is_never_put_beside_the_first() {
    let wanted = record("TXT", "v=spf1 include:_spf.mx.cloudflare.net ~all");
    let found = [record("TXT", "\"v=spf1 include:lanternworks.net -all\"")];
    assert_eq!(standing(&wanted, &found), Standing::Clashing);
}

#[test]
fn a_domain_keeps_the_policy_it_already_has() {
    let wanted = record("TXT", "v=DMARC1; p=none");
    let found = [record("TXT", "\"v=DMARC1; p=reject\"")];
    assert_eq!(standing(&wanted, &found), Standing::Present);
}

#[test]
fn another_text_at_the_same_name_is_no_obstacle() {
    let wanted = record("TXT", "v=spf1 include:_spf.mx.cloudflare.net ~all");
    let found = [record("TXT", "kiln-verification=7")];
    assert_eq!(standing(&wanted, &found), Standing::Absent);
}
