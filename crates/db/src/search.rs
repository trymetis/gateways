use jiff::Timestamp;
use metis_gateway_contract::calendar::CalendarTerm;
use metis_gateway_contract::contacts::ContactTerm;
use metis_gateway_contract::drive::DriveTerm;
use metis_gateway_contract::mail::{MailState, MailTerm};
use metis_gateway_contract::search::{Query, SearchError, SearchQuery, SearchText};

use crate::database::Value;
use crate::encode::name;
use crate::statements::{After, Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Messages,
    Entries,
    Events,
    Contacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    From,
    To,
    Cc,
    Subject,
    Body,
    Filenames,
    DeliveredTo,
    Folder,
    HasAttachments,
    Read,
    Starred,
    Date,
    EntryName,
    MediaType,
    Kind,
    Parent,
    Modified,
    Trashed,
    Title,
    Description,
    Location,
    Attendees,
    Organizer,
    Status,
    Start,
    ContactName,
    Email,
    Phone,
    Organization,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Text { field: Field, text: SearchText },
    Equals { field: Field, value: Value },
    AtLeast { field: Field, value: Timestamp },
    Below { field: Field, value: Timestamp },
    Unset(Field),
    Flag { field: Field, set: bool },
    InGroup(String),
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keyset {
    pub key: Value,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    pub target: Target,
    pub account: String,
    pub condition: Condition,
    pub range: Option<Range>,
    pub after: Keyset,
    pub limit: i64,
}

fn condition<T>(
    query: &Query<T>,
    term: &dyn Fn(&T) -> Result<Condition, SearchError>,
) -> Result<Condition, SearchError> {
    Ok(match query {
        Query::And(children) => Condition::All(
            children
                .iter()
                .map(|child| condition(child, term))
                .collect::<Result<_, _>>()?,
        ),
        Query::Or(children) => Condition::Any(
            children
                .iter()
                .map(|child| condition(child, term))
                .collect::<Result<_, _>>()?,
        ),
        Query::Not(child) => Condition::Not(Box::new(condition(child, term)?)),
        Query::Term(found) => term(found)?,
    })
}

fn text(field: Field, text: &SearchText) -> Condition {
    Condition::Text {
        field,
        text: text.clone(),
    }
}

fn equals(field: Field, value: impl Into<Value>) -> Condition {
    Condition::Equals {
        field,
        value: value.into(),
    }
}

pub fn mail(
    query: &SearchQuery<MailTerm>,
    account: &str,
    after: After,
    limit: i64,
) -> Result<Search, SearchError> {
    let condition = condition(query.query(), &|term| {
        Ok(match term {
            MailTerm::From(found) => text(Field::From, found),
            MailTerm::To(found) => text(Field::To, found),
            MailTerm::Cc(found) => text(Field::Cc, found),
            MailTerm::DeliveredTo(found) => text(Field::DeliveredTo, found),
            MailTerm::Subject(found) => text(Field::Subject, found),
            MailTerm::Body(found) => text(Field::Body, found),
            MailTerm::Filename(found) => text(Field::Filenames, found),
            MailTerm::Folder(folder) => equals(Field::Folder, name(*folder)),
            MailTerm::HasAttachment => Condition::Flag {
                field: Field::HasAttachments,
                set: true,
            },
            MailTerm::Is(MailState::Read) => Condition::Flag {
                field: Field::Read,
                set: true,
            },
            MailTerm::Is(MailState::Unread) => Condition::Flag {
                field: Field::Read,
                set: false,
            },
            MailTerm::Is(MailState::Starred) => Condition::Flag {
                field: Field::Starred,
                set: true,
            },
            MailTerm::After(date) => Condition::AtLeast {
                field: Field::Date,
                value: query.end_of(*date)?,
            },
            MailTerm::Before(date) => Condition::Below {
                field: Field::Date,
                value: query.start_of(*date)?,
            },
        })
    })?;
    Ok(Search {
        target: Target::Messages,
        account: account.to_owned(),
        condition,
        range: None,
        after: Keyset {
            key: Value::from(after.key),
            seq: after.seq,
        },
        limit,
    })
}

pub fn drive(
    query: &SearchQuery<DriveTerm>,
    account: &str,
    after_name: &str,
    after_seq: i64,
    limit: i64,
) -> Result<Search, SearchError> {
    let condition = condition(query.query(), &|term| {
        Ok(match term {
            DriveTerm::Name(found) => text(Field::EntryName, found),
            DriveTerm::Media(found) => text(Field::MediaType, found),
            DriveTerm::Type(kind) => equals(Field::Kind, name(*kind)),
            DriveTerm::In(parent) => equals(Field::Parent, parent.as_str()),
            DriveTerm::After(date) => Condition::AtLeast {
                field: Field::Modified,
                value: query.end_of(*date)?,
            },
            DriveTerm::Before(date) => Condition::Below {
                field: Field::Modified,
                value: query.start_of(*date)?,
            },
        })
    })?;
    Ok(Search {
        target: Target::Entries,
        account: account.to_owned(),
        condition: Condition::All(vec![Condition::Unset(Field::Trashed), condition]),
        range: None,
        after: Keyset {
            key: Value::from(after_name),
            seq: after_seq,
        },
        limit,
    })
}

pub fn calendar(
    query: &SearchQuery<CalendarTerm>,
    account: &str,
    range: Range,
    after: After,
    limit: i64,
) -> Result<Search, SearchError> {
    let condition = condition(query.query(), &|term| {
        Ok(match term {
            CalendarTerm::Title(found) => text(Field::Title, found),
            CalendarTerm::Description(found) => text(Field::Description, found),
            CalendarTerm::Location(found) => text(Field::Location, found),
            CalendarTerm::Attendee(found) => text(Field::Attendees, found),
            CalendarTerm::Organizer(found) => text(Field::Organizer, found),
            CalendarTerm::Status(status) => equals(Field::Status, name(*status)),
            CalendarTerm::After(date) => Condition::AtLeast {
                field: Field::Start,
                value: query.end_of(*date)?,
            },
            CalendarTerm::Before(date) => Condition::Below {
                field: Field::Start,
                value: query.start_of(*date)?,
            },
        })
    })?;
    Ok(Search {
        target: Target::Events,
        account: account.to_owned(),
        condition,
        range: Some(range),
        after: Keyset {
            key: Value::from(after.key),
            seq: after.seq,
        },
        limit,
    })
}

pub fn contacts(
    query: &SearchQuery<ContactTerm>,
    account: &str,
    after_name: &str,
    after_seq: i64,
    limit: i64,
) -> Result<Search, SearchError> {
    let condition = condition(query.query(), &|term| {
        Ok(match term {
            ContactTerm::Name(found) => text(Field::ContactName, found),
            ContactTerm::Email(found) => text(Field::Email, found),
            ContactTerm::Phone(found) => text(Field::Phone, found),
            ContactTerm::Organization(found) => text(Field::Organization, found),
            ContactTerm::Group(group) => Condition::InGroup(group.as_str().to_owned()),
        })
    })?;
    Ok(Search {
        target: Target::Contacts,
        account: account.to_owned(),
        condition,
        range: None,
        after: Keyset {
            key: Value::from(after_name),
            seq: after_seq,
        },
        limit,
    })
}
