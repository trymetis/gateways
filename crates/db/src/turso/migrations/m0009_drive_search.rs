use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0009_drive_search",
    Component::Drive,
    &["CREATE INDEX drive_search ON drive_entries USING fts (name, media_type)"],
);
