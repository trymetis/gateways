use super::*;
use crate::cloudflare::api::{Action, Matcher};

const WORKER_NAME: &str = "metis-gateway-kilnworks-test";

fn rule(id: &str, address: Option<&str>, kind: &str, to: &str) -> Rule {
    Rule {
        id: id.to_owned(),
        enabled: true,
        matchers: vec![Matcher {
            kind: if address.is_some() { "literal" } else { "all" }.to_owned(),
            field: address.map(|_| "to".to_owned()),
            value: address.map(str::to_owned),
        }],
        actions: vec![Action {
            kind: kind.to_owned(),
            value: vec![to.to_owned()],
        }],
    }
}

fn ours(id: &str, address: Option<&str>) -> Rule {
    rule(id, address, "worker", WORKER_NAME)
}

fn elsewhere(id: &str, address: Option<&str>) -> Rule {
    rule(id, address, "forward", "ana@lanternworks.net")
}

fn addresses(list: &[&str]) -> Vec<EmailAddress> {
    list.iter()
        .map(|address| address.parse().unwrap())
        .collect()
}

#[test]
fn a_new_gateway_takes_every_address() {
    let plan = plan(&[], None, WORKER_NAME, &[]);
    assert_eq!(
        plan,
        Plan {
            catch_all: Some(json!({
                "name": "Metis gateway",
                "enabled": true,
                "matchers": [{ "type": "all" }],
                "actions": [{ "type": "worker", "value": ["metis-gateway-kilnworks-test"] }],
            })),
            ..Plan::default()
        }
    );
}

#[test]
fn a_catch_all_that_goes_elsewhere_is_named_before_it_is_taken() {
    let plan = plan(&[], Some(&elsewhere("all", None)), WORKER_NAME, &[]);
    assert_eq!(plan.taken, ["every other address"]);
}

#[test]
fn a_catch_all_that_is_off_is_taken_without_a_word() {
    let mut off = elsewhere("all", None);
    off.enabled = false;
    let plan = plan(&[], Some(&off), WORKER_NAME, &[]);
    assert_eq!(plan.taken, [""; 0]);
    assert!(plan.catch_all.is_some());
}

#[test]
fn an_update_leaves_the_routing_as_it_is() {
    let by_address = [ours("rule-1", Some("ana@kilnworks.test"))];
    assert_eq!(plan(&by_address, None, WORKER_NAME, &[]), Plan::default());
    let catch_all = ours("all", None);
    assert_eq!(
        plan(&[], Some(&catch_all), WORKER_NAME, &[]),
        Plan::default()
    );
}

#[test]
fn the_named_addresses_are_the_only_ones_that_arrive() {
    let rules = [
        ours("rule-1", Some("Ana@kilnworks.test")),
        ours("rule-2", Some("bo@kilnworks.test")),
        elsewhere("rule-3", Some("cleo@kilnworks.test")),
        elsewhere("rule-4", Some("dov@kilnworks.test")),
    ];
    let wanted = addresses(&["ana@kilnworks.test", "cleo@kilnworks.test"]);
    let plan = plan(&rules, Some(&ours("all", None)), WORKER_NAME, &wanted);
    assert_eq!(
        plan,
        Plan {
            taken: vec!["cleo@kilnworks.test".to_owned()],
            delete: vec!["rule-3".to_owned(), "rule-2".to_owned()],
            add: vec![json!({
                "name": "Metis gateway cleo@kilnworks.test",
                "enabled": true,
                "matchers": [
                    { "type": "literal", "field": "to", "value": "cleo@kilnworks.test" }
                ],
                "actions": [{ "type": "worker", "value": ["metis-gateway-kilnworks-test"] }],
            })],
            catch_all: Some(json!({
                "name": "Metis gateway",
                "enabled": false,
                "matchers": [{ "type": "all" }],
                "actions": [{ "type": "drop" }],
            })),
        }
    );
}

#[test]
fn a_removal_touches_only_the_gateways_own_rules() {
    let rules = [
        ours("rule-1", Some("ana@kilnworks.test")),
        elsewhere("rule-2", Some("bo@kilnworks.test")),
    ];
    let plan = removal(&rules, Some(&elsewhere("all", None)), WORKER_NAME);
    assert_eq!(
        plan,
        Plan {
            delete: vec!["rule-1".to_owned()],
            ..Plan::default()
        }
    );
}
