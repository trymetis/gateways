use std::borrow::Cow;

use metis_gateway_contract::calendar::{CalendarTerm, EventStatus};
use metis_gateway_contract::contacts::ContactTerm;
use metis_gateway_contract::drive::{DriveTerm, EntryKind};
use metis_gateway_contract::mail::{MailState, MailTerm};
use metis_gateway_contract::search::{Query, SearchError, SearchQuery, SearchText};

use crate::database::{Statement, Value};
use crate::encode::folder_name;
use crate::sqlite::calendar::{EVENT_COLUMNS, IN_RANGE};
use crate::sqlite::contacts::CONTACT_COLUMNS;
use crate::sqlite::drive::ENTRY_COLUMNS;
use crate::sqlite::mail::SUMMARY_COLUMNS;
use crate::statements::{After, Range};

#[derive(Debug, Default)]
struct Filter {
    sql: String,
    params: Vec<Value>,
}

impl Filter {
    fn condition(&mut self, sql: &str, params: impl IntoIterator<Item = Value>) {
        self.sql.push_str(sql);
        self.params.extend(params);
    }

    fn text(&mut self, table: &str, column: &str, text: &SearchText) {
        let phrase = format!("{column} : \"{}\"", text.as_str().replace('"', "\"\""));
        self.condition(
            &format!("seq IN (SELECT rowid FROM {table} WHERE {table} MATCH ?)"),
            [Value::from(phrase)],
        );
    }
}

fn walk<T>(
    query: &Query<T>,
    filter: &mut Filter,
    term: &dyn Fn(&T, &mut Filter) -> Result<(), SearchError>,
) -> Result<(), SearchError> {
    match query {
        Query::And(children) | Query::Or(children) => {
            let joiner = if matches!(query, Query::And(_)) {
                " AND "
            } else {
                " OR "
            };
            filter.sql.push('(');
            for (index, child) in children.iter().enumerate() {
                if index > 0 {
                    filter.sql.push_str(joiner);
                }
                walk(child, filter, term)?;
            }
            filter.sql.push(')');
        }
        Query::Not(child) => {
            filter.sql.push_str("NOT (");
            walk(child, filter, term)?;
            filter.sql.push(')');
        }
        Query::Term(found) => term(found, filter)?,
    }
    Ok(())
}

const fn statement(sql: String, params: Vec<Value>) -> Statement {
    Statement {
        sql: Cow::Owned(sql),
        params,
    }
}

pub fn mail(
    query: &SearchQuery<MailTerm>,
    account: &str,
    after: After,
    limit: i64,
) -> Result<Statement, SearchError> {
    let mut filter = Filter::default();
    walk(query.query(), &mut filter, &|term, filter| {
        match term {
            MailTerm::From(text) => filter.text("message_search", "search_from", text),
            MailTerm::To(text) => filter.text("message_search", "search_to", text),
            MailTerm::Cc(text) => filter.text("message_search", "search_cc", text),
            MailTerm::Subject(text) => filter.text("message_search", "subject", text),
            MailTerm::Body(text) => filter.text("message_search", "search_body", text),
            MailTerm::Filename(text) => filter.text("message_search", "search_filenames", text),
            MailTerm::Folder(folder) => {
                filter.condition("folder = ?", [Value::from(folder_name(*folder))]);
            }
            MailTerm::HasAttachment => filter.condition("has_attachments = 1", []),
            MailTerm::Is(MailState::Read) => filter.condition("read = 1", []),
            MailTerm::Is(MailState::Unread) => filter.condition("read = 0", []),
            MailTerm::Is(MailState::Starred) => filter.condition("starred = 1", []),
            MailTerm::After(date) => {
                filter.condition("date >= ?", [Value::from(query.end_of(*date)?)]);
            }
            MailTerm::Before(date) => {
                filter.condition("date < ?", [Value::from(query.start_of(*date)?)]);
            }
        }
        Ok(())
    })?;
    let mut params = vec![Value::from(account)];
    params.extend(filter.params);
    params.extend([
        Value::from(after.key),
        Value::from(after.key),
        Value::from(after.seq),
        Value::from(limit),
    ]);
    Ok(statement(
        format!(
            "SELECT {SUMMARY_COLUMNS} FROM messages
            WHERE account = ? AND {}
                AND (date < ? OR (date = ? AND seq < ?))
            ORDER BY date DESC, seq DESC LIMIT ?",
            filter.sql
        ),
        params,
    ))
}

pub fn drive(
    query: &SearchQuery<DriveTerm>,
    account: &str,
    after_name: &str,
    after_seq: i64,
    limit: i64,
) -> Result<Statement, SearchError> {
    let mut filter = Filter::default();
    walk(query.query(), &mut filter, &|term, filter| {
        match term {
            DriveTerm::Name(text) => filter.text("drive_search", "name", text),
            DriveTerm::Media(text) => filter.text("drive_search", "media_type", text),
            DriveTerm::Type(EntryKind::File) => filter.condition("kind = 'file'", []),
            DriveTerm::Type(EntryKind::Folder) => filter.condition("kind = 'folder'", []),
            DriveTerm::In(parent) => {
                filter.condition("parent = ?", [Value::from(parent.as_str())]);
            }
            DriveTerm::After(date) => {
                filter.condition("modified_at >= ?", [Value::from(query.end_of(*date)?)]);
            }
            DriveTerm::Before(date) => {
                filter.condition("modified_at < ?", [Value::from(query.start_of(*date)?)]);
            }
        }
        Ok(())
    })?;
    let mut params = vec![Value::from(account)];
    params.extend(filter.params);
    params.extend([
        Value::from(after_name),
        Value::from(after_name),
        Value::from(after_seq),
        Value::from(limit),
    ]);
    Ok(statement(
        format!(
            "SELECT {ENTRY_COLUMNS} FROM drive_entries
            WHERE account = ? AND {}
                AND (name > ? OR (name = ? AND seq > ?))
            ORDER BY name, seq LIMIT ?",
            filter.sql
        ),
        params,
    ))
}

const fn status_name(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Confirmed => "confirmed",
        EventStatus::Tentative => "tentative",
        EventStatus::Cancelled => "cancelled",
    }
}

pub fn calendar(
    query: &SearchQuery<CalendarTerm>,
    account: &str,
    range: Range,
    after: After,
    limit: i64,
) -> Result<Statement, SearchError> {
    let mut filter = Filter::default();
    walk(query.query(), &mut filter, &|term, filter| {
        match term {
            CalendarTerm::Title(text) => filter.text("calendar_search", "title", text),
            CalendarTerm::Description(text) => {
                filter.text("calendar_search", "description", text);
            }
            CalendarTerm::Location(text) => filter.text("calendar_search", "location", text),
            CalendarTerm::Attendee(text) => {
                filter.text("calendar_search", "search_attendees", text);
            }
            CalendarTerm::Organizer(text) => {
                filter.text("calendar_search", "search_organizer", text);
            }
            CalendarTerm::Status(status) => {
                filter.condition("status = ?", [Value::from(status_name(*status))]);
            }
            CalendarTerm::After(date) => {
                filter.condition("start_key >= ?", [Value::from(query.end_of(*date)?)]);
            }
            CalendarTerm::Before(date) => {
                filter.condition("start_key < ?", [Value::from(query.start_of(*date)?)]);
            }
        }
        Ok(())
    })?;
    let mut params = vec![
        Value::from(account),
        Value::from(range.to),
        Value::from(range.from),
        Value::from(range.to),
        Value::from(range.to),
        Value::from(range.from),
        Value::from(range.to),
        Value::from(range.from),
    ];
    params.extend(filter.params);
    params.extend([
        Value::from(after.key),
        Value::from(after.key),
        Value::from(after.seq),
        Value::from(limit),
    ]);
    Ok(statement(
        format!(
            "SELECT {EVENT_COLUMNS} FROM calendar_events
            WHERE account = ? AND {IN_RANGE} AND {}
                AND (start_key > ? OR (start_key = ? AND seq > ?))
            ORDER BY start_key, seq LIMIT ?",
            filter.sql
        ),
        params,
    ))
}

pub fn contacts(
    query: &SearchQuery<ContactTerm>,
    account: &str,
    after_name: &str,
    after_seq: i64,
    limit: i64,
) -> Result<Statement, SearchError> {
    let mut filter = Filter::default();
    walk(query.query(), &mut filter, &|term, filter| {
        match term {
            ContactTerm::Name(text) => filter.text("contact_search", "search_name", text),
            ContactTerm::Email(text) => filter.text("contact_search", "search_email", text),
            ContactTerm::Phone(text) => filter.text("contact_search", "search_phone", text),
            ContactTerm::Organization(text) => {
                filter.text("contact_search", "search_organization", text);
            }
            ContactTerm::Group(group) => filter.condition(
                "id IN (SELECT contact FROM contact_group_members
                    WHERE account = ? AND group_id = ?)",
                [Value::from(account), Value::from(group.as_str())],
            ),
        }
        Ok(())
    })?;
    let mut params = vec![Value::from(account)];
    params.extend(filter.params);
    params.extend([
        Value::from(after_name),
        Value::from(after_name),
        Value::from(after_seq),
        Value::from(limit),
    ]);
    Ok(statement(
        format!(
            "SELECT {CONTACT_COLUMNS} FROM contacts
            WHERE account = ? AND {}
                AND (display_name > ? OR (display_name = ? AND seq > ?))
            ORDER BY display_name, seq LIMIT ?",
            filter.sql
        ),
        params,
    ))
}
