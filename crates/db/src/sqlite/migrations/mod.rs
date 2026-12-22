pub(crate) mod m0000_accounts;
pub(crate) mod m0001_oauth;
pub(crate) mod m0002_subscriptions;
pub(crate) mod m0003_changes;
pub(crate) mod m0004_mail;
pub(crate) mod m0005_drive;
pub(crate) mod m0006_calendar;
pub(crate) mod m0007_contacts;
mod m0008_mail_search;
mod m0009_drive_search;
mod m0010_calendar_search;
mod m0011_contacts_search;
pub(crate) mod m0012_pending_deliveries;
pub(crate) mod m0013_deleted_messages;

use crate::migrate::check;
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
