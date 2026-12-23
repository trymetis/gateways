use metis_gateway_contract::search::SearchText;

use crate::database::Statement;
use crate::search::{Field, Search, Target};
use crate::sqlite::search::{Writer, column, render_with};

pub fn render(search: &Search) -> Statement {
    render_with(search, fts)
}

fn fts(writer: &mut Writer, target: Target, field: Field, text: &SearchText) {
    let (table, columns) = match target {
        Target::Messages => (
            "messages",
            "search_from, search_to, search_cc, subject, search_body, search_filenames, delivered_to",
        ),
        Target::Entries => ("drive_entries", "name, media_type"),
        Target::Events => (
            "calendar_events",
            "title, description, location, search_attendees, search_organizer",
        ),
        Target::Contacts => (
            "contacts",
            "search_name, search_email, search_phone, search_organization",
        ),
    };
    let phrase = text.as_str().replace('\\', "\\\\").replace('"', "\\\"");
    writer.push(&format!(
        "seq IN (SELECT seq FROM {table} WHERE fts_match({columns}, "
    ));
    writer.bind(format!("{}:\"{phrase}\"", column(field)));
    writer.push("))");
}
