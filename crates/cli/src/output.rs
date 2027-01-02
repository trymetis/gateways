use std::io::Write;

use serde::Serialize;
use serde_json::{Value, json};

use crate::answer::{Added, Changed, DnsRecord, Run};

const VERSION: u8 = 1;
const NOTHING: &str = "-";
const CONTAINER: &str = "metis-gateway";

pub fn print_line(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn envelope(answer: &impl Serialize) -> String {
    let mut envelope = json!(answer);
    envelope["version"] = json!(VERSION);
    envelope.to_string()
}

pub fn print_json(name: &str, value: &impl Serialize) {
    print_line(&envelope(&json!({ name: value })));
}

pub fn print_progress(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

pub fn print_done(json: bool, text: &str) {
    if json {
        print_line(&envelope(&json!({})));
    } else {
        print_line(text);
    }
}

fn words(key: &str) -> String {
    key.chars().fold(String::new(), |mut words, letter| {
        if letter.is_uppercase() {
            words.push(' ');
        }
        words.extend(letter.to_lowercase());
        words
    })
}

fn label(key: &str) -> String {
    let words = words(key);
    let mut letters = words.chars();
    letters.next().map_or_default(|first| {
        let mut label: String = first.to_uppercase().collect();
        label.push_str(letters.as_str());
        label
    })
}

fn cell(value: &Value) -> String {
    match value {
        Value::Null => NOTHING.to_owned(),
        Value::Bool(true) => "yes".to_owned(),
        Value::Bool(false) => "no".to_owned(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(cell).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

fn aligned<const COLUMNS: usize>(rows: &[[String; COLUMNS]]) -> String {
    let widths: [usize; COLUMNS] = std::array::from_fn(|column| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or(0)
    });
    let lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:width$}"))
                .collect();
            cells.join("  ").trim_end().to_owned()
        })
        .collect();
    lines.join("\n")
}

fn table<const COLUMNS: usize>(rows: &[impl Serialize], columns: [&str; COLUMNS]) -> String {
    if rows.is_empty() {
        return "There are none.".to_owned();
    }
    let mut all = vec![columns.map(|column| words(column).to_uppercase())];
    all.extend(rows.iter().map(|row| {
        let row = json!(row);
        columns.map(|column| cell(&row[column]))
    }));
    aligned(&all)
}

pub fn print_table<const COLUMNS: usize>(rows: &[impl Serialize], columns: [&str; COLUMNS]) {
    print_line(&table(rows, columns));
}

fn record<const FIELDS: usize>(value: &impl Serialize, fields: [&str; FIELDS]) -> String {
    let value = json!(value);
    aligned(&fields.map(|field| [label(field), cell(&value[field])]))
}

pub fn print_record<const FIELDS: usize>(value: &impl Serialize, fields: [&str; FIELDS]) {
    print_line(&record(value, fields));
}

fn start_line(run: &Run) -> String {
    let volume = run
        .volume
        .map_or_default(|folder| format!(" -v {CONTAINER}:{folder}"));
    format!(
        "docker run -d --name {CONTAINER} --env-file gateway.env -p {0}:{0}{volume} {1}",
        run.port,
        run.image.as_deref().unwrap_or("\"$image\""),
    )
}

fn restart_lines(run: &Run) -> String {
    let kept = if run.image.is_none() {
        format!("image=$(docker inspect --format '{{{{.Config.Image}}}}' {CONTAINER})\n")
    } else {
        String::new()
    };
    format!(
        "{kept}docker stop {CONTAINER} && docker rm {CONTAINER}\n{}",
        start_line(run)
    )
}

fn print_settings(run: &Run) {
    print_line("\nThe gateway's settings, to keep in a file named gateway.env:");
    for (name, value) in &run.environment {
        print_line(&format!("{name}={value}"));
    }
}

fn print_start(run: &Run) {
    print_settings(run);
    print_line("\nStart it with those settings:");
    print_line(&start_line(run));
}

fn print_restart(run: &Run) {
    print_settings(run);
    print_line("\nPut a container with those settings in the place of the one that runs now:");
    print_line(&restart_lines(run));
}

pub fn print_changed(json: bool, text: &str, changed: &Changed) {
    if json {
        print_line(&envelope(changed));
        return;
    }
    print_line(text);
    if let Some(run) = &changed.run {
        print_restart(run);
    }
}

pub fn print_added(json: bool, added: &Added) {
    if json {
        print_line(&envelope(added));
        return;
    }
    print_record(&added.gateway, ["provider", "release", "domain", "url"]);
    if let Some(key) = &added.admin_key {
        print_line(&format!("\nAdmin key  {key}"));
    }
    if let Some(client) = &added.client {
        print_line("\nThe client an app connects with:");
        print_record(client, ["id", "secret"]);
    }
    if added.admin_key.is_some() || added.client.is_some() {
        print_line("\nThe keys are shown only once.");
    }
    let missing: Vec<&DnsRecord> = added.dns.iter().filter(|record| !record.added).collect();
    if !missing.is_empty() {
        print_line(
            "\nThese DNS records are missing, or another one at the same name is in their way:",
        );
        print_table(&missing, ["type", "name", "value", "priority"]);
    }
    if let Some(run) = &added.run {
        if added.admin_key.is_some() {
            print_start(run);
        } else {
            print_restart(run);
        }
    }
}

#[cfg(test)]
mod tests;
