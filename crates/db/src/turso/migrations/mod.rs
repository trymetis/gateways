mod m0008_mail_search;
mod m0009_drive_search;
mod m0010_calendar_search;
mod m0011_contacts_search;

use crate::migrate::check;
use crate::sqlite::migrations::{
    m0000_accounts, m0001_oauth, m0002_subscriptions, m0003_changes, m0004_mail, m0005_drive,
    m0006_calendar, m0007_contacts, m0012_pending_deliveries, m0013_deleted_messages,
};
use crate::statements::Migration;

pub const MIGRATIONS: &[Migration] = &[
    m0000_accounts::MIGRATION,
    m0001_oauth::MIGRATION,
    m0002_subscriptions::MIGRATION,
    m0003_changes::MIGRATION,
    m0004_mail::MIGRATION,
    m0005_drive::MIGRATION,
    m0006_calendar::MIGRATION,
    m0007_contacts::MIGRATION,
    m0008_mail_search::MIGRATION,
    m0009_drive_search::MIGRATION,
    m0010_calendar_search::MIGRATION,
    m0011_contacts_search::MIGRATION,
    m0012_pending_deliveries::MIGRATION,
    m0013_deleted_messages::MIGRATION,
];

const _: () = check(MIGRATIONS);
