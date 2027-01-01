use super::api::Record;
use crate::answer::DnsRecord;

const SENDERS: &str = "v=spf1";
const POLICY: &str = "v=dmarc1";
const MAIL: &str = "MX";
const BETWEEN_STRINGS: &str = "\" \"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Present,
    Absent,
    Clashing,
}

fn plain(content: &str) -> String {
    content
        .replace(BETWEEN_STRINGS, "")
        .trim_matches('"')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub fn standing(record: &DnsRecord, found: &[Record], wanted: &[DnsRecord]) -> Standing {
    let content = plain(&record.value);
    let found: Vec<String> = found.iter().map(|found| plain(&found.content)).collect();
    let same_kind =
        |kind| content.starts_with(kind) && found.iter().any(|found| found.starts_with(kind));
    let foreign = |found: &String| wanted.iter().all(|wanted| plain(&wanted.value) != *found);
    if record.kind == MAIL && found.iter().any(foreign) {
        Standing::Clashing
    } else if same_kind(POLICY) || found.contains(&content) {
        Standing::Present
    } else if same_kind(SENDERS) {
        Standing::Clashing
    } else {
        Standing::Absent
    }
}

#[cfg(test)]
mod tests;
