use super::*;

fn wanted(kind: &str, value: &str) -> DnsRecord {
    DnsRecord::new(
        kind.to_owned(),
        "kilnworks.test".to_owned(),
        value.to_owned(),
        None,
    )
}

fn found(kind: &str, content: &str) -> [Record; 1] {
    [Record {
        kind: kind.to_owned(),
        name: "kilnworks.test".to_owned(),
        content: content.to_owned(),
        priority: None,
    }]
}

fn stands(record: &DnsRecord, found: &[Record]) -> Standing {
    standing(record, found, std::slice::from_ref(record))
}

#[test]
fn a_record_is_recognised_through_quotes_case_and_a_final_dot() {
    assert_eq!(
        stands(
            &wanted("TXT", "v=DKIM1; p=glaze"),
            &found("TXT", "\"v=dkim1; p=glaze\"")
        ),
        Standing::Present
    );
    assert_eq!(
        stands(
            &wanted("MX", "route1.mx.cloudflare.net."),
            &found("MX", "route1.mx.cloudflare.net")
        ),
        Standing::Present
    );
}

#[test]
fn a_long_key_asked_for_as_one_string_and_listed_as_two_is_recognised() {
    let first = format!("v=DKIM1; k=rsa; p={}", "glazekiln".repeat(26));
    let second = "conestone".repeat(17);
    assert_eq!(
        stands(
            &wanted("TXT", &format!("\"{first}{second}\"")),
            &found("TXT", &format!("\"{first}\" \"{second}\""))
        ),
        Standing::Present
    );
}

#[test]
fn a_second_sender_policy_is_never_put_beside_the_first() {
    assert_eq!(
        stands(
            &wanted("TXT", "v=spf1 include:_spf.mx.cloudflare.net ~all"),
            &found("TXT", "\"v=spf1 include:lanternworks.net -all\"")
        ),
        Standing::Clashing
    );
}

#[test]
fn a_domain_keeps_the_policy_it_already_has() {
    assert_eq!(
        stands(
            &wanted("TXT", "v=DMARC1; p=none"),
            &found("TXT", "\"v=DMARC1; p=reject\"")
        ),
        Standing::Present
    );
}

#[test]
fn another_text_at_the_same_name_is_no_obstacle() {
    assert_eq!(
        stands(
            &wanted("TXT", "v=spf1 include:_spf.mx.cloudflare.net ~all"),
            &found("TXT", "kiln-verification=7")
        ),
        Standing::Absent
    );
}

#[test]
fn mail_that_goes_elsewhere_is_left_alone() {
    let ours = wanted("MX", "inbound-smtp.eu-west-1.amazonaws.com");
    let theirs = found("MX", "mx.lanternworks.net");
    assert_eq!(stands(&ours, &theirs), Standing::Clashing);
}

#[test]
fn a_mail_server_in_place_beside_another_services_is_not_settled() {
    let ours = wanted("MX", "route1.mx.cloudflare.net.");
    let [standing] = found("MX", "route1.mx.cloudflare.net");
    let [theirs] = found("MX", "mx.lanternworks.net");
    assert_eq!(stands(&ours, &[standing, theirs]), Standing::Clashing);
}

#[test]
fn a_second_mail_server_of_the_same_set_is_added_beside_the_first() {
    let set = [
        wanted("MX", "route1.mx.cloudflare.net"),
        wanted("MX", "route2.mx.cloudflare.net"),
    ];
    let first = found("MX", "route1.mx.cloudflare.net");
    assert_eq!(standing(&set[1], &first, &set), Standing::Absent);
}
