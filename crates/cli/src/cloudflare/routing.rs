use metis_gateway_contract::address::EmailAddress;
use serde_json::{Value, json};

use super::api::Rule;

const LITERAL: &str = "literal";
const WORKER: &str = "worker";
const DROP: &str = "drop";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub taken: Vec<String>,
    pub delete: Vec<String>,
    pub add: Vec<Value>,
    pub catch_all: Option<Value>,
}

fn reaches(rule: &Rule, worker: &str) -> bool {
    rule.actions
        .iter()
        .any(|action| action.kind == WORKER && action.value.iter().any(|name| name == worker))
}

fn address(rule: &Rule) -> Option<&str> {
    rule.matchers
        .iter()
        .find(|matcher| matcher.kind == LITERAL)
        .and_then(|matcher| matcher.value.as_deref())
}

fn catch_all(worker: Option<&str>) -> Value {
    let action = worker.map_or_else(
        || json!({ "type": DROP }),
        |worker| json!({ "type": WORKER, "value": [worker] }),
    );
    json!({
        "name": "Metis gateway",
        "enabled": worker.is_some(),
        "matchers": [{ "type": "all" }],
        "actions": [action],
    })
}

fn to_worker(address: &EmailAddress, worker: &str) -> Value {
    json!({
        "name": format!("Metis gateway {address}"),
        "enabled": true,
        "matchers": [{ "type": LITERAL, "field": "to", "value": address }],
        "actions": [{ "type": WORKER, "value": [worker] }],
    })
}

fn everything(rules: &[Rule], current: Option<&Rule>, worker: &str) -> Plan {
    let by_address = rules
        .iter()
        .any(|rule| address(rule).is_some() && reaches(rule, worker));
    let ours = current.is_some_and(|rule| rule.enabled && reaches(rule, worker));
    if by_address || ours {
        return Plan::default();
    }
    let taken = current
        .is_some_and(|rule| rule.enabled && rule.actions.iter().any(|action| action.kind != DROP));
    Plan {
        taken: if taken {
            vec!["every other address".to_owned()]
        } else {
            Vec::new()
        },
        catch_all: Some(catch_all(Some(worker))),
        ..Plan::default()
    }
}

pub fn plan(
    rules: &[Rule],
    current: Option<&Rule>,
    worker: &str,
    addresses: &[EmailAddress],
) -> Plan {
    if addresses.is_empty() {
        return everything(rules, current, worker);
    }
    let mut plan = Plan::default();
    for wanted in addresses {
        let mut routed = false;
        for rule in rules {
            if !address(rule).is_some_and(|found| found.eq_ignore_ascii_case(wanted.as_str())) {
                continue;
            }
            if rule.enabled && reaches(rule, worker) {
                routed = true;
                continue;
            }
            plan.delete.push(rule.id.clone());
            if rule.enabled {
                plan.taken.push(wanted.to_string());
            }
        }
        if !routed {
            plan.add.push(to_worker(wanted, worker));
        }
    }
    for rule in rules.iter().filter(|rule| reaches(rule, worker)) {
        let wanted = address(rule).is_none_or(|found| {
            addresses
                .iter()
                .any(|wanted| wanted.as_str().eq_ignore_ascii_case(found))
        });
        if !wanted {
            plan.delete.push(rule.id.clone());
        }
    }
    plan.catch_all = current
        .filter(|rule| rule.enabled && reaches(rule, worker))
        .map(|_| catch_all(None));
    plan
}

pub fn removal(rules: &[Rule], current: Option<&Rule>, worker: &str) -> Plan {
    Plan {
        delete: rules
            .iter()
            .filter(|rule| address(rule).is_some() && reaches(rule, worker))
            .map(|rule| rule.id.clone())
            .collect(),
        catch_all: current
            .filter(|rule| reaches(rule, worker))
            .map(|_| catch_all(None)),
        ..Plan::default()
    }
}

#[cfg(test)]
mod tests;
