use std::ops::Range;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use metis_gateway_contract::address::{EmailAddress, HeaderText, Mailbox};
use metis_gateway_contract::calendar::{
    Conference, ConferencePhone, DateTimeAt, DateTimeValue, EventTime, RecurrenceLine,
};
use metis_gateway_contract::contacts::{
    ContactCard, LabeledEmail, LabeledValue, Name, PostalAddress,
};
use metis_gateway_contract::id::GroupId;
use metis_gateway_contract::mail::{
    Delivery, DeliveryStatus, HeaderBlock, HeaderName, HeaderNameError, MessageHeader,
    MessageIdHeader, Unsubscribe,
};
use serde_json::{Map, Value as Json, json};

use crate::database::DatabaseError;

const fn bad(what: &'static str) -> DatabaseError {
    DatabaseError::Stored(what)
}

pub fn parse(text: &str, what: &'static str) -> Result<Json, DatabaseError> {
    serde_json::from_str(text).map_err(|_| bad(what))
}

fn field<'a>(value: &'a Json, name: &str) -> Option<&'a Json> {
    value.get(name).filter(|found| !found.is_null())
}

fn text(value: &Json, name: &str, what: &'static str) -> Result<String, DatabaseError> {
    field(value, name)
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| bad(what))
}

fn optional_text(value: &Json, name: &str) -> Option<String> {
    field(value, name).and_then(Json::as_str).map(str::to_owned)
}

fn flag(value: &Json, name: &str) -> bool {
    field(value, name).and_then(Json::as_bool).unwrap_or(false)
}

fn number(value: &Json, name: &str, what: &'static str) -> Result<u32, DatabaseError> {
    field(value, name)
        .and_then(Json::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| bad(what))
}

fn list<'a>(value: &'a Json, what: &'static str) -> Result<&'a Vec<Json>, DatabaseError> {
    value.as_array().ok_or_else(|| bad(what))
}

fn checked<T: TryFrom<String>>(value: String, what: &'static str) -> Result<T, DatabaseError> {
    T::try_from(value).map_err(|_| bad(what))
}

pub fn mailbox(mailbox: &Mailbox) -> Json {
    json!({
        "address": mailbox.address.as_str(),
        "name": mailbox.name.as_ref().map(HeaderText::as_str),
    })
}

pub fn mailbox_from(value: &Json) -> Result<Mailbox, DatabaseError> {
    const WHAT: &str = "an address";
    Ok(Mailbox {
        address: checked::<EmailAddress>(text(value, "address", WHAT)?, WHAT)?,
        name: optional_text(value, "name")
            .map(|name| checked::<HeaderText>(name, WHAT))
            .transpose()?,
    })
}

pub fn mailboxes(mailboxes: &[Mailbox]) -> String {
    Json::Array(mailboxes.iter().map(mailbox).collect()).to_string()
}

pub fn mailboxes_from(text: &str) -> Result<Vec<Mailbox>, DatabaseError> {
    const WHAT: &str = "an address list";
    list(&parse(text, WHAT)?, WHAT)?
        .iter()
        .map(mailbox_from)
        .collect()
}

pub fn mailbox_text(mailbox: &Mailbox) -> String {
    mailbox.name.as_ref().map_or_else(
        || mailbox.address.as_str().to_owned(),
        |name| format!("{} {}", name.as_str(), mailbox.address.as_str()),
    )
}

pub fn mailboxes_text(mailboxes: &[Mailbox]) -> String {
    mailboxes
        .iter()
        .map(mailbox_text)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn message_ids(ids: &[MessageIdHeader]) -> String {
    Json::Array(
        ids.iter()
            .map(|id| Json::String(id.as_str().to_owned()))
            .collect(),
    )
    .to_string()
}

pub fn message_ids_from(text: &str) -> Result<Vec<MessageIdHeader>, DatabaseError> {
    const WHAT: &str = "a list of Message-IDs";
    list(&parse(text, WHAT)?, WHAT)?
        .iter()
        .map(|id| {
            id.as_str()
                .ok_or_else(|| bad(WHAT))
                .and_then(|id| checked(id.to_owned(), WHAT))
        })
        .collect()
}

pub fn unsubscribe(unsubscribe: &Unsubscribe) -> String {
    json!({
        "url": unsubscribe.url,
        "mailto": unsubscribe.mailto,
        "oneClick": unsubscribe.one_click,
    })
    .to_string()
}

pub fn unsubscribe_from(text: &str) -> Result<Unsubscribe, DatabaseError> {
    let value = parse(text, "an unsubscribe link")?;
    Ok(Unsubscribe {
        url: optional_text(&value, "url"),
        mailto: optional_text(&value, "mailto"),
        one_click: flag(&value, "oneClick"),
    })
}

const fn status_name(status: DeliveryStatus) -> &'static str {
    match status {
        DeliveryStatus::Queued => "queued",
        DeliveryStatus::Sent => "sent",
        DeliveryStatus::Delivered => "delivered",
        DeliveryStatus::Deferred => "deferred",
        DeliveryStatus::Bounced => "bounced",
        DeliveryStatus::Failed => "failed",
    }
}

fn status_of(name: &str) -> Option<DeliveryStatus> {
    Some(match name {
        "queued" => DeliveryStatus::Queued,
        "sent" => DeliveryStatus::Sent,
        "delivered" => DeliveryStatus::Delivered,
        "deferred" => DeliveryStatus::Deferred,
        "bounced" => DeliveryStatus::Bounced,
        "failed" => DeliveryStatus::Failed,
        _ => return None,
    })
}

pub fn delivery(delivery: &Delivery) -> String {
    json!({
        "status": status_name(delivery.status),
        "detail": delivery.detail,
        "at": delivery.at.as_microsecond(),
    })
    .to_string()
}

pub fn delivery_from(text: &str) -> Result<Delivery, DatabaseError> {
    const WHAT: &str = "a delivery status";
    let value = parse(text, WHAT)?;
    Ok(Delivery {
        status: status_of(&self::text(&value, "status", WHAT)?).ok_or_else(|| bad(WHAT))?,
        detail: optional_text(&value, "detail"),
        at: field(&value, "at")
            .and_then(Json::as_i64)
            .and_then(|at| Timestamp::from_microsecond(at).ok())
            .ok_or_else(|| bad(WHAT))?,
    })
}

fn range(range: &Range<u32>) -> Json {
    json!([range.start, range.end])
}

fn range_from(value: Option<&Json>, what: &'static str) -> Result<Range<u32>, DatabaseError> {
    let pair = value.and_then(Json::as_array).ok_or_else(|| bad(what))?;
    let point = |index: usize| {
        pair.get(index)
            .and_then(Json::as_u64)
            .and_then(|point| u32::try_from(point).ok())
            .ok_or_else(|| bad(what))
    };
    Ok(point(0)?..point(1)?)
}

const fn reason_name(reason: &HeaderNameError) -> &'static str {
    match reason {
        HeaderNameError::Empty => "empty",
        HeaderNameError::Character => "character",
    }
}

pub fn header_block(block: &HeaderBlock) -> String {
    json!({
        "range": range(&block.range),
        "headers": block.headers.iter().map(|header| json!({
            "position": header.position,
            "name": header.name.as_str(),
            "nameRange": range(&header.name_range),
            "value": header.value,
            "raw": range(&header.raw),
        })).collect::<Vec<_>>(),
        "invalid": block.invalid.iter().map(|header| json!({
            "position": header.position,
            "nameRange": range(&header.name_range),
            "raw": range(&header.raw),
            "reason": reason_name(&header.reason),
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

pub fn headers_from(text: &str) -> Result<Vec<MessageHeader>, DatabaseError> {
    const WHAT: &str = "a header block";
    let value = parse(text, WHAT)?;
    let headers = field(&value, "headers").ok_or_else(|| bad(WHAT))?;
    list(headers, WHAT)?
        .iter()
        .map(|header| {
            Ok(MessageHeader {
                position: number(header, "position", WHAT)?,
                name: checked::<HeaderName>(self::text(header, "name", WHAT)?, WHAT)?,
                name_range: range_from(field(header, "nameRange"), WHAT)?,
                value: self::text(header, "value", WHAT)?,
                raw: range_from(field(header, "raw"), WHAT)?,
            })
        })
        .collect()
}

pub fn event_time(time: &EventTime) -> String {
    match time {
        EventTime::Date(date) => json!({ "date": date.to_string() }),
        EventTime::At(at) => {
            let mut object = Map::new();
            match at.value() {
                DateTimeValue::Instant(instant) => {
                    object.insert("instant".to_owned(), Json::String(instant.to_string()));
                }
                DateTimeValue::Local(local) => {
                    object.insert("local".to_owned(), Json::String(local.to_string()));
                }
            }
            object.insert(
                "zone".to_owned(),
                at.zone()
                    .map_or(Json::Null, |zone| Json::String(zone.as_str().to_owned())),
            );
            Json::Object(object)
        }
    }
    .to_string()
}

pub fn event_time_from(text: &str) -> Result<EventTime, DatabaseError> {
    const WHAT: &str = "an event time";
    let value = parse(text, WHAT)?;
    if let Some(date) = optional_text(&value, "date") {
        return date
            .parse::<Date>()
            .map(EventTime::Date)
            .map_err(|_| bad(WHAT));
    }
    let moment = if let Some(instant) = optional_text(&value, "instant") {
        DateTimeValue::Instant(instant.parse::<Timestamp>().map_err(|_| bad(WHAT))?)
    } else {
        DateTimeValue::Local(
            self::text(&value, "local", WHAT)?
                .parse::<DateTime>()
                .map_err(|_| bad(WHAT))?,
        )
    };
    let zone = optional_text(&value, "zone")
        .map(|zone| checked(zone, WHAT))
        .transpose()?;
    DateTimeAt::new(moment, zone)
        .map(EventTime::At)
        .map_err(|_| bad(WHAT))
}

pub fn recurrence(lines: &[RecurrenceLine]) -> String {
    Json::Array(
        lines
            .iter()
            .map(|line| Json::String(line.as_str().to_owned()))
            .collect(),
    )
    .to_string()
}

pub fn recurrence_from(text: &str) -> Result<Vec<RecurrenceLine>, DatabaseError> {
    const WHAT: &str = "a recurrence";
    list(&parse(text, WHAT)?, WHAT)?
        .iter()
        .map(|line| {
            line.as_str()
                .ok_or_else(|| bad(WHAT))
                .and_then(|line| checked(line.to_owned(), WHAT))
        })
        .collect()
}

pub fn conference(conference: &Conference) -> String {
    json!({
        "url": conference.url,
        "name": conference.name,
        "meetingId": conference.meeting_id,
        "passcode": conference.passcode,
        "phones": conference.phones.iter().map(|phone| json!({
            "number": phone.number,
            "label": phone.label,
            "pin": phone.pin,
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

pub fn conference_from(text: &str) -> Result<Conference, DatabaseError> {
    const WHAT: &str = "meeting details";
    let value = parse(text, WHAT)?;
    let phones = field(&value, "phones").map_or(Ok(Vec::new()), |phones| {
        list(phones, WHAT)?
            .iter()
            .map(|phone| {
                Ok(ConferencePhone {
                    number: self::text(phone, "number", WHAT)?,
                    label: optional_text(phone, "label"),
                    pin: optional_text(phone, "pin"),
                })
            })
            .collect::<Result<Vec<_>, DatabaseError>>()
    })?;
    Ok(Conference {
        url: optional_text(&value, "url"),
        name: optional_text(&value, "name"),
        meeting_id: optional_text(&value, "meetingId"),
        passcode: optional_text(&value, "passcode"),
        phones,
    })
}

fn labeled_value(value: &LabeledValue) -> Json {
    json!({ "label": value.label, "value": value.value, "primary": value.primary })
}

fn labeled_value_from(value: &Json, what: &'static str) -> Result<LabeledValue, DatabaseError> {
    Ok(LabeledValue {
        label: optional_text(value, "label"),
        value: text(value, "value", what)?,
        primary: flag(value, "primary"),
    })
}

pub fn card(card: &ContactCard) -> String {
    json!({
        "name": {
            "display": card.name.display,
            "given": card.name.given,
            "middle": card.name.middle,
            "family": card.name.family,
            "prefix": card.name.prefix,
            "suffix": card.name.suffix,
        },
        "nickname": card.nickname,
        "organization": card.organization,
        "department": card.department,
        "title": card.title,
        "emails": card.emails.iter().map(|email| json!({
            "label": email.label,
            "address": email.address.as_str(),
            "primary": email.primary,
        })).collect::<Vec<_>>(),
        "phones": card.phones.iter().map(labeled_value).collect::<Vec<_>>(),
        "addresses": card.addresses.iter().map(|address| json!({
            "label": address.label,
            "street": address.street,
            "locality": address.locality,
            "region": address.region,
            "postalCode": address.postal_code,
            "country": address.country,
        })).collect::<Vec<_>>(),
        "urls": card.urls.iter().map(labeled_value).collect::<Vec<_>>(),
        "birthday": card.birthday.map(|birthday| birthday.to_string()),
        "notes": card.notes,
        "groups": card.groups.iter().map(GroupId::as_str).collect::<Vec<_>>(),
    })
    .to_string()
}

pub fn card_from(text: &str) -> Result<ContactCard, DatabaseError> {
    const WHAT: &str = "a contact card";
    let value = parse(text, WHAT)?;
    let name = field(&value, "name").ok_or_else(|| bad(WHAT))?;
    let items = |name: &str| {
        field(&value, name).map_or(Ok(&[][..]), |items| list(items, WHAT).map(Vec::as_slice))
    };
    Ok(ContactCard {
        name: Name {
            display: self::text(name, "display", WHAT)?,
            given: optional_text(name, "given"),
            middle: optional_text(name, "middle"),
            family: optional_text(name, "family"),
            prefix: optional_text(name, "prefix"),
            suffix: optional_text(name, "suffix"),
        },
        nickname: optional_text(&value, "nickname"),
        organization: optional_text(&value, "organization"),
        department: optional_text(&value, "department"),
        title: optional_text(&value, "title"),
        emails: items("emails")?
            .iter()
            .map(|email| {
                Ok(LabeledEmail {
                    label: optional_text(email, "label"),
                    address: checked(self::text(email, "address", WHAT)?, WHAT)?,
                    primary: flag(email, "primary"),
                })
            })
            .collect::<Result<_, DatabaseError>>()?,
        phones: items("phones")?
            .iter()
            .map(|phone| labeled_value_from(phone, WHAT))
            .collect::<Result<_, _>>()?,
        addresses: items("addresses")?
            .iter()
            .map(|address| PostalAddress {
                label: optional_text(address, "label"),
                street: optional_text(address, "street"),
                locality: optional_text(address, "locality"),
                region: optional_text(address, "region"),
                postal_code: optional_text(address, "postalCode"),
                country: optional_text(address, "country"),
            })
            .collect(),
        urls: items("urls")?
            .iter()
            .map(|url| labeled_value_from(url, WHAT))
            .collect::<Result<_, _>>()?,
        birthday: optional_text(&value, "birthday")
            .map(|birthday| birthday.parse::<Date>().map_err(|_| bad(WHAT)))
            .transpose()?,
        notes: optional_text(&value, "notes"),
        groups: items("groups")?
            .iter()
            .map(|group| {
                group
                    .as_str()
                    .ok_or_else(|| bad(WHAT))
                    .and_then(|group| checked(group.to_owned(), WHAT))
            })
            .collect::<Result<_, _>>()?,
    })
}

pub const fn folder_name(folder: metis_gateway_contract::mail::Folder) -> &'static str {
    use metis_gateway_contract::mail::Folder;
    match folder {
        Folder::Inbox => "inbox",
        Folder::Sent => "sent",
        Folder::Drafts => "drafts",
        Folder::Archive => "archive",
        Folder::Spam => "spam",
        Folder::Trash => "trash",
    }
}

pub fn folder_of(name: &str) -> Result<metis_gateway_contract::mail::Folder, DatabaseError> {
    use metis_gateway_contract::mail::Folder;
    Ok(match name {
        "inbox" => Folder::Inbox,
        "sent" => Folder::Sent,
        "drafts" => Folder::Drafts,
        "archive" => Folder::Archive,
        "spam" => Folder::Spam,
        "trash" => Folder::Trash,
        _ => return Err(bad("a folder")),
    })
}

pub fn resource_of(name: &str) -> Result<metis_gateway_contract::meta::Resource, DatabaseError> {
    use metis_gateway_contract::meta::Resource;
    Ok(match name {
        "mail" => Resource::Mail,
        "drive" => Resource::Drive,
        "calendar" => Resource::Calendar,
        "contacts" => Resource::Contacts,
        _ => return Err(bad("a resource")),
    })
}
