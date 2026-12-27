use std::collections::HashMap;
use std::fmt;

use icalendar::Property;
use metis_gateway_contract::contacts::{Contact, ContactCard, Group, LabeledValue, PostalAddress};
use metis_gateway_contract::id::GroupId;

use crate::lines::{Block, single_line};

const PRODUCT: &str = "-//Metis//Gateway//EN";
const UNNAMED: &str = "Unnamed";
const NO_YEAR: &str = "1604";
const NO_YEAR_BIRTHDAY: &str = "BDAY;X-APPLE-OMIT-YEAR=1604";
const REVISION: &str = "%Y%m%dT%H%M%SZ";

fn escaped(value: &str) -> String {
    let mut written = String::with_capacity(value.len());
    let mut rest = value.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\\' | ',' | ';' => {
                written.push('\\');
                written.push(c);
            }
            '\r' if rest.peek() == Some(&'\n') => {}
            '\n' | '\r' => written.push_str("\\n"),
            c if c.is_control() => {}
            c => written.push(c),
        }
    }
    written
}

fn listed<const N: usize>(parts: [Option<&String>; N]) -> String {
    parts
        .map(|part| part.map_or_else(String::new, |part| escaped(part)))
        .join(";")
}

struct Card {
    lines: Vec<Property>,
    labels: usize,
}

impl Card {
    fn add(&mut self, name: &str, value: String) {
        self.lines.push(Property::new(name, value));
    }

    fn text(&mut self, name: &str, value: Option<&String>) {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            self.add(name, escaped(value));
        }
    }

    fn labeled(&mut self, name: &str, label: Option<&String>, primary: bool, value: String) {
        let label = label
            .map(|label| label.trim())
            .filter(|label| !label.is_empty());
        let preferred = if primary { ";TYPE=PREF" } else { "" };
        let is_type = |label: &str| {
            label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        };
        match label {
            None => self.add(&format!("{name}{preferred}"), value),
            Some(label) if is_type(label) => {
                let kind = if label.eq_ignore_ascii_case("mobile") {
                    "CELL".to_owned()
                } else {
                    label.to_ascii_uppercase()
                };
                self.add(&format!("{name};TYPE={kind}{preferred}"), value);
            }
            Some(label) => {
                self.labels += 1;
                let item = format!("item{}", self.labels);
                self.add(&format!("{item}.{name}{preferred}"), value);
                self.add(&format!("{item}.X-ABLabel"), escaped(label));
            }
        }
    }
}

fn shown_name(card: &ContactCard) -> String {
    let email = card.emails.first().map(|email| email.address.to_string());
    [
        Some(card.name.display.clone()),
        card.organization.clone(),
        email,
    ]
    .into_iter()
    .flatten()
    .find(|name| !name.trim().is_empty())
    .unwrap_or_else(|| UNNAMED.to_owned())
}

fn postal(address: &PostalAddress) -> String {
    listed([
        None,
        None,
        address.street.as_ref(),
        address.locality.as_ref(),
        address.region.as_ref(),
        address.postal_code.as_ref(),
        address.country.as_ref(),
    ])
}

fn card(contact: &Contact, groups: &HashMap<&GroupId, &str>) -> Block {
    let details = &contact.card;
    let name = &details.name;
    let mut card = Card {
        lines: Vec::new(),
        labels: 0,
    };
    card.add("VERSION", "3.0".to_owned());
    card.add("PRODID", PRODUCT.to_owned());
    card.add("UID", contact.id.to_string());
    card.add("REV", contact.updated_at.strftime(REVISION).to_string());
    card.add("FN", escaped(&shown_name(details)));
    card.add(
        "N",
        listed([
            name.family.as_ref(),
            name.given.as_ref(),
            name.middle.as_ref(),
            name.prefix.as_ref(),
            name.suffix.as_ref(),
        ]),
    );
    card.text("NICKNAME", details.nickname.as_ref());
    if details.organization.is_some() || details.department.is_some() {
        card.add(
            "ORG",
            listed([details.organization.as_ref(), details.department.as_ref()]),
        );
    }
    card.text("TITLE", details.title.as_ref());
    for email in &details.emails {
        let address = escaped(email.address.as_str());
        card.labeled("EMAIL", email.label.as_ref(), email.primary, address);
    }
    let labeled =
        |card: &mut Card, name: &str, values: &[LabeledValue], write: fn(&str) -> String| {
            for value in values {
                card.labeled(
                    name,
                    value.label.as_ref(),
                    value.primary,
                    write(&value.value),
                );
            }
        };
    labeled(&mut card, "TEL", &details.phones, escaped);
    for address in &details.addresses {
        card.labeled("ADR", address.label.as_ref(), false, postal(address));
    }
    labeled(&mut card, "URL", &details.urls, single_line);
    if let Some(birthday) = &details.birthday {
        match birthday.day_without_year() {
            Some(day) => card.add(NO_YEAR_BIRTHDAY, format!("{NO_YEAR}-{day}")),
            None => card.add("BDAY", birthday.to_string()),
        }
    }
    card.text("NOTE", details.notes.as_ref());
    let names: Vec<String> = details
        .groups
        .iter()
        .filter_map(|group| groups.get(group))
        .map(|name| escaped(name))
        .collect();
    if !names.is_empty() {
        card.add("CATEGORIES", names.join(","));
    }
    Block {
        name: "VCARD",
        lines: card.lines,
        blocks: Vec::new(),
    }
}

pub fn write(contacts: &[Contact], groups: &[Group]) -> Result<String, fmt::Error> {
    let names = groups
        .iter()
        .map(|group| (&group.id, group.name.as_str()))
        .collect();
    let mut file = String::new();
    for contact in contacts {
        card(contact, &names).write(&mut file)?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests;
