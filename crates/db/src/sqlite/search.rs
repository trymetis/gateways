use std::borrow::Cow;

use metis_gateway_contract::search::SearchText;

use crate::database::{Statement, Value};
use crate::search::{Condition, Field, Search, Target};

pub type Text = fn(&mut Writer, Target, Field, &SearchText);

#[derive(Debug, Default)]
pub struct Writer {
    sql: String,
    params: Vec<Value>,
}

impl Writer {
    pub fn push(&mut self, sql: &str) {
        self.sql.push_str(sql);
    }

    pub fn bind(&mut self, value: impl Into<Value>) {
        self.sql.push('?');
        self.params.push(value.into());
    }

    fn statement(self) -> Statement {
        Statement {
            sql: Cow::Owned(self.sql),
            params: self.params,
        }
    }
}

pub const fn column(field: Field) -> &'static str {
    match field {
        Field::From => "search_from",
        Field::To => "search_to",
        Field::Cc => "search_cc",
        Field::Subject => "subject",
        Field::Body => "search_body",
        Field::Filenames => "search_filenames",
        Field::DeliveredTo => "delivered_to",
        Field::Folder => "folder",
        Field::HasAttachments => "has_attachments",
        Field::Read => "read",
        Field::Starred => "starred",
        Field::Date => "date",
        Field::EntryName => "name",
        Field::MediaType => "media_type",
        Field::Kind => "kind",
        Field::Parent => "parent",
        Field::Modified => "modified_at",
        Field::Trashed => "trashed_at",
        Field::Title => "title",
        Field::Description => "description",
        Field::Location => "location",
        Field::Attendees => "search_attendees",
        Field::Organizer => "search_organizer",
        Field::Status => "status",
        Field::Start => "start_key",
        Field::ContactName => "search_name",
        Field::Email => "search_email",
        Field::Phone => "search_phone",
        Field::Organization => "search_organization",
    }
}

pub fn render(search: &Search) -> Statement {
    render_with(search, fts5)
}

pub fn render_with(search: &Search, text: Text) -> Statement {
    let (columns, table, key, descending) = match search.target {
        Target::Messages => (
            "seq, id, thread, folder, sender, recipients, subject, snippet, date, read, starred,
                has_attachments",
            "messages",
            "date",
            true,
        ),
        Target::Entries => (
            "seq, id, coalesce(parent, ''), name, kind, size, media_type, created_at, modified_at,
                trashed_at, trashed_from",
            "drive_entries",
            "name",
            false,
        ),
        Target::Events => (
            "seq, id, series, original_start, title, description, location, starts, ends,
                status, recurrence, conference, created_at, updated_at, start_key,
                group_slug, uid, sequence, stamped_at",
            "calendar_events",
            "start_key",
            false,
        ),
        Target::Contacts => (
            "seq, id, version, display_name, card, updated_at",
            "contacts",
            "display_name",
            false,
        ),
    };
    let mut writer = Writer::default();
    writer.push(&format!("SELECT {columns} FROM {table}\nWHERE account = "));
    writer.bind(search.account.as_str());
    if let Some(range) = search.range {
        writer.push("\n    AND ((recurring = 0 AND series IS NULL AND start_key < ");
        writer.bind(range.to);
        writer.push(" AND end_key > ");
        writer.bind(range.from);
        writer.push(")\n        OR (recurring = 1 AND start_key < ");
        writer.bind(range.to);
        writer.push(")\n        OR (series IS NOT NULL AND ((original_key < ");
        writer.bind(range.to);
        writer.push(" + 50400000000 AND original_key >= ");
        writer.bind(range.from);
        writer.push(" - 50400000000)\n            OR (start_key < ");
        writer.bind(range.to);
        writer.push(" AND end_key > ");
        writer.bind(range.from);
        writer.push("))))");
    }
    writer.push("\n    AND ");
    condition(&mut writer, search, &search.condition, text);
    let side = if descending { "<" } else { ">" };
    writer.push(&format!("\n    AND ({key} {side} "));
    writer.bind(search.after.key.clone());
    writer.push(&format!(" OR ({key} = "));
    writer.bind(search.after.key.clone());
    writer.push(&format!(" AND seq {side} "));
    writer.bind(search.after.seq);
    writer.push("))");
    if descending {
        writer.push(&format!("\nORDER BY {key} DESC, seq DESC LIMIT "));
    } else {
        writer.push(&format!("\nORDER BY {key}, seq LIMIT "));
    }
    writer.bind(search.limit);
    writer.statement()
}

fn condition(writer: &mut Writer, search: &Search, condition: &Condition, text: Text) {
    match condition {
        Condition::Text { field, text: found } => text(writer, search.target, *field, found),
        Condition::Equals { field, value } => {
            writer.push(&format!("{} = ", column(*field)));
            writer.bind(value.clone());
        }
        Condition::AtLeast { field, value } => {
            writer.push(&format!("{} >= ", column(*field)));
            writer.bind(*value);
        }
        Condition::Below { field, value } => {
            writer.push(&format!("{} < ", column(*field)));
            writer.bind(*value);
        }
        Condition::Unset(field) => writer.push(&format!("{} IS NULL", column(*field))),
        Condition::Flag { field, set } => {
            writer.push(&format!("{} = {}", column(*field), u8::from(*set)));
        }
        Condition::InGroup(group) => {
            writer.push("id IN (SELECT contact FROM contact_group_members WHERE account = ");
            writer.bind(search.account.as_str());
            writer.push(" AND group_id = ");
            writer.bind(group.as_str());
            writer.push(")");
        }
        Condition::All(children) => join(writer, search, children, " AND ", text),
        Condition::Any(children) => join(writer, search, children, " OR ", text),
        Condition::Not(child) => {
            writer.push("NOT (");
            self::condition(writer, search, child, text);
            writer.push(")");
        }
    }
}

fn join(writer: &mut Writer, search: &Search, children: &[Condition], joiner: &str, text: Text) {
    writer.push("(");
    for (index, child) in children.iter().enumerate() {
        if index > 0 {
            writer.push(joiner);
        }
        condition(writer, search, child, text);
    }
    writer.push(")");
}

fn fts5(writer: &mut Writer, target: Target, field: Field, text: &SearchText) {
    let table = match target {
        Target::Messages => "message_search",
        Target::Entries => "drive_search",
        Target::Events => "calendar_search",
        Target::Contacts => "contact_search",
    };
    writer.push(&format!(
        "seq IN (SELECT rowid FROM {table} WHERE {table} MATCH "
    ));
    writer.bind(format!(
        "{} : \"{}\"",
        column(field),
        text.as_str().replace('"', "\"\"")
    ));
    writer.push(")");
}
