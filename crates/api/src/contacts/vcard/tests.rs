use metis_gateway_contract::contacts::{LabeledEmail, Name};

use super::*;
use crate::fakes::{at, id};

fn contact(card: ContactCard) -> Contact {
    Contact {
        id: id("contact-3"),
        etag: id("4"),
        card,
        updated_at: at("2026-03-02T10:15:00Z"),
    }
}

fn bare() -> ContactCard {
    ContactCard {
        name: Name {
            display: String::new(),
            given: None,
            middle: None,
            family: None,
            prefix: None,
            suffix: None,
        },
        nickname: None,
        organization: None,
        department: None,
        title: None,
        emails: Vec::new(),
        phones: Vec::new(),
        addresses: Vec::new(),
        urls: Vec::new(),
        birthday: None,
        notes: None,
        groups: Vec::new(),
    }
}

fn value(label: Option<&str>, value: &str, primary: bool) -> LabeledValue {
    LabeledValue {
        label: label.map(str::to_owned),
        value: value.to_owned(),
        primary,
    }
}

#[test]
fn a_card_is_written_with_every_field() {
    let card = ContactCard {
        name: Name {
            display: "Dr. Odile Marchetti".to_owned(),
            given: Some("Odile".to_owned()),
            middle: Some("Lucia".to_owned()),
            family: Some("Marchetti".to_owned()),
            prefix: Some("Dr.".to_owned()),
            suffix: Some("PhD".to_owned()),
        },
        nickname: Some("Dilly".to_owned()),
        organization: Some("Lantern Works; Glass, Clay".to_owned()),
        department: Some("Glazes".to_owned()),
        title: Some("Head of colour".to_owned()),
        emails: vec![
            LabeledEmail {
                label: Some("work".to_owned()),
                address: id("odile@lanternworks.net"),
                primary: true,
            },
            LabeledEmail {
                label: None,
                address: id("odile@kilnhouse.example"),
                primary: false,
            },
        ],
        phones: vec![
            value(Some("Mobile"), "+351 912 000 111", false),
            value(Some("Kiln room"), "+351 213 000 222", true),
        ],
        addresses: vec![PostalAddress {
            label: Some("home".to_owned()),
            street: Some("Rua do Forno, 7".to_owned()),
            locality: Some("Lisboa".to_owned()),
            region: Some("Lisboa District".to_owned()),
            postal_code: Some("1100-250".to_owned()),
            country: Some("Portugal".to_owned()),
        }],
        urls: vec![value(
            Some("blog"),
            "https://lanternworks.net/?a=1,2",
            false,
        )],
        birthday: Some("1987-03-04".parse().unwrap()),
        notes: Some("Bring tiles.\nAllergic to C:\\dust".to_owned()),
        groups: vec![id("group-1"), id("group-9")],
    };
    let groups = [Group {
        id: id("group-1"),
        name: id("Kiln, crew"),
    }];
    assert_eq!(
        write(&[contact(card)], &groups)
            .unwrap()
            .replace("\r\n", "\n"),
        "BEGIN:VCARD\n\
         VERSION:3.0\n\
         PRODID:-//Metis//Gateway//EN\n\
         UID:contact-3\n\
         REV:20260302T101500Z\n\
         FN:Dr. Odile Marchetti\n\
         N:Marchetti;Odile;Lucia;Dr.;PhD\n\
         NICKNAME:Dilly\n\
         ORG:Lantern Works\\; Glass\\, Clay;Glazes\n\
         TITLE:Head of colour\n\
         EMAIL;TYPE=WORK;TYPE=PREF:odile@lanternworks.net\n\
         EMAIL:odile@kilnhouse.example\n\
         TEL;TYPE=CELL:+351 912 000 111\n\
         item1.TEL;TYPE=PREF:+351 213 000 222\n\
         item1.X-ABLabel:Kiln room\n\
         ADR;TYPE=HOME:;;Rua do Forno\\, 7;Lisboa;Lisboa District;1100-250;Portugal\n\
         URL;TYPE=BLOG:https://lanternworks.net/?a=1,2\n\
         BDAY:1987-03-04\n\
         NOTE:Bring tiles.\\nAllergic to C:\\\\dust\n\
         CATEGORIES:Kiln\\, crew\n\
         END:VCARD\n"
    );
}

#[test]
fn a_card_always_has_a_name() {
    let named = |card: ContactCard| {
        let file = write(&[contact(card)], &[]).unwrap();
        let line = file.lines().find(|line| line.starts_with("FN:")).unwrap();
        line.to_owned()
    };
    let with_email = ContactCard {
        emails: vec![LabeledEmail {
            label: None,
            address: id("odile@lanternworks.net"),
            primary: false,
        }],
        ..bare()
    };
    let with_company = ContactCard {
        organization: Some("Lantern Works".to_owned()),
        ..with_email.clone()
    };
    assert_eq!(
        [bare(), with_email, with_company].map(named),
        [
            "FN:Unnamed",
            "FN:odile@lanternworks.net",
            "FN:Lantern Works"
        ]
    );
}

#[test]
fn no_value_can_start_a_line_of_its_own() {
    let hostile = "x\r\nEND:VCARD\r\nBEGIN:VCARD\rFN:Mallory\n";
    let card = ContactCard {
        notes: Some(hostile.to_owned()),
        title: Some(hostile.to_owned()),
        phones: vec![value(Some(hostile), hostile, false)],
        urls: vec![value(None, hostile, false)],
        ..bare()
    };
    let file = write(&[contact(card)], &[]).unwrap();
    let starts = |word: &str| file.lines().filter(|line| line.starts_with(word)).count();
    assert_eq!((starts("BEGIN:"), starts("END:"), starts("FN:")), (1, 1, 1));
    assert!(!file.replace("\r\n", "").contains(['\r', '\n']));
}

#[test]
fn a_birthday_without_a_year_is_written_as_apples_contacts_write_it() {
    let card = ContactCard {
        birthday: Some(id("--05-14")),
        ..bare()
    };
    let file = write(&[contact(card)], &[]).unwrap();
    let line = file.lines().find(|line| line.starts_with("BDAY"));
    assert_eq!(line, Some("BDAY;X-APPLE-OMIT-YEAR=1604:1604-05-14"));
}
