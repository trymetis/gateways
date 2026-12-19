use metis_gateway_contract::calendar::CalendarTerm;
use metis_gateway_contract::contacts::ContactTerm;
use metis_gateway_contract::drive::DriveTerm;
use metis_gateway_contract::mail::MailTerm;
use metis_gateway_contract::search::{SearchError, SearchQuery};

use crate::database::Statement;

pub type Migration = &'static [&'static str];

#[derive(Debug, Clone, Copy)]
pub struct Versions {
    pub accounts: usize,
    pub oauth: usize,
    pub subscriptions: usize,
    pub changes: usize,
    pub mail: usize,
    pub drive: usize,
    pub calendar: usize,
    pub contacts: usize,
}

pub const VERSIONS: Versions = Versions {
    accounts: 1,
    oauth: 1,
    subscriptions: 1,
    changes: 1,
    mail: 1,
    drive: 1,
    calendar: 1,
    contacts: 1,
};

#[derive(Debug, Clone, Copy)]
pub struct Migrations {
    pub accounts: &'static [Migration],
    pub oauth: &'static [Migration],
    pub subscriptions: &'static [Migration],
    pub changes: &'static [Migration],
    pub mail: &'static [Migration],
    pub drive: &'static [Migration],
    pub calendar: &'static [Migration],
    pub contacts: &'static [Migration],
}

#[derive(Debug, Clone, Copy)]
pub struct SchemaStatements {
    pub create: &'static str,
    pub versions: &'static str,
    pub record: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct AccountStatements {
    pub create: &'static str,
    pub add_codes: &'static str,
    pub list: &'static str,
    pub find: &'static str,
    pub state: &'static str,
    pub credentials: &'static str,
    pub count_failure: &'static str,
    pub refuse_until: &'static str,
    pub clear_failures: &'static str,
    pub set_password_with_link: &'static str,
    pub set_password_with_code: &'static str,
    pub clear_codes_after: &'static str,
    pub add_codes_after: &'static str,
    pub consume_link_after: &'static str,
    pub add_link: &'static str,
    pub delete: &'static str,
    pub purge_codes: &'static str,
    pub purge_links: &'static str,
    pub purge_account: &'static str,
    pub profile: &'static str,
    pub set_display_name: &'static str,
    pub set_avatar: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct OAuthStatements {
    pub create_client: &'static str,
    pub client: &'static str,
    pub clients: &'static str,
    pub update_client: &'static str,
    pub delete_client_access: &'static str,
    pub delete_client_refresh: &'static str,
    pub delete_client_codes: &'static str,
    pub delete_client_tokens: &'static str,
    pub delete_client_grants: &'static str,
    pub delete_client: &'static str,
    pub save_code: &'static str,
    pub take_code: &'static str,
    pub create_grant: &'static str,
    pub add_access: &'static str,
    pub add_refresh: &'static str,
    pub widen_grant: &'static str,
    pub add_access_for_grant: &'static str,
    pub add_refresh_for_grant: &'static str,
    pub grant: &'static str,
    pub access: &'static str,
    pub refresh_state: &'static str,
    pub replace_refresh: &'static str,
    pub add_access_after_replace: &'static str,
    pub add_refresh_after_replace: &'static str,
    pub save_client_token: &'static str,
    pub client_access: &'static str,
    pub revoke_access: &'static str,
    pub revoke_refresh: &'static str,
    pub revoke_client_token: &'static str,
    pub revoke_grant_access: &'static str,
    pub revoke_grant_refresh: &'static str,
    pub revoke_grant: &'static str,
    pub revoke_account_access: &'static str,
    pub revoke_account_refresh: &'static str,
    pub revoke_account_codes: &'static str,
    pub revoke_account_grants: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct SubscriptionStatements {
    pub create: &'static str,
    pub get: &'static str,
    pub list: &'static str,
    pub renew: &'static str,
    pub delete: &'static str,
    pub watchers: &'static str,
    pub mark_failing: &'static str,
    pub failing_since: &'static str,
    pub clear_failing: &'static str,
    pub end_for_grant: &'static str,
    pub end_for_client: &'static str,
    pub end_for_account: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ChangeStatements {
    pub record: &'static str,
    pub since: &'static str,
    pub oldest: &'static str,
    pub latest_item: &'static str,
    pub purge: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct MailStatements {
    pub list: &'static str,
    pub ids: &'static str,
    pub get: &'static str,
    pub thread_page: &'static str,
    pub thread_summaries: &'static str,
    pub thread_messages: &'static str,
    pub attachments: &'static str,
    pub attachments_of_many: &'static str,
    pub thread_of_key: &'static str,
    pub find_by_message_id: &'static str,
    pub find_by_provider_id: &'static str,
    pub header_block: &'static str,
    pub insert: &'static str,
    pub insert_attachment: &'static str,
    pub raw_key: &'static str,
    pub update: &'static str,
    pub delete_attachments: &'static str,
    pub set_flags: &'static str,
    pub folders: &'static str,
    pub move_to: &'static str,
    pub delete_many_attachments: &'static str,
    pub delete_many: &'static str,
    pub attachment: &'static str,
    pub set_delivery: &'static str,
    pub raw_keys: &'static str,
    pub purge_attachments: &'static str,
    pub purge: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct DriveStatements {
    pub list: &'static str,
    pub get: &'static str,
    pub quota: &'static str,
    pub insert_entry: &'static str,
    pub ancestors: &'static str,
    pub update_entry: &'static str,
    pub subtree: &'static str,
    pub add_reference: &'static str,
    pub file: &'static str,
    pub file_references: &'static str,
    pub delete_entries: &'static str,
    pub drop_references: &'static str,
    pub delete_file: &'static str,
    pub insert_upload: &'static str,
    pub upload: &'static str,
    pub record_part: &'static str,
    pub parts: &'static str,
    pub insert_file: &'static str,
    pub delete_parts: &'static str,
    pub delete_upload: &'static str,
    pub blob_keys: &'static str,
    pub purge_parts: &'static str,
    pub purge_uploads: &'static str,
    pub purge_entries: &'static str,
    pub purge_files: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct CalendarStatements {
    pub list: &'static str,
    pub get: &'static str,
    pub attendees: &'static str,
    pub attendees_of_many: &'static str,
    pub override_of: &'static str,
    pub insert: &'static str,
    pub insert_attendee: &'static str,
    pub update: &'static str,
    pub delete_attendees: &'static str,
    pub delete_series_attendees: &'static str,
    pub delete_series: &'static str,
    pub respond: &'static str,
    pub touch: &'static str,
    pub purge_attendees: &'static str,
    pub purge: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ContactStatements {
    pub list: &'static str,
    pub get: &'static str,
    pub group_exists: &'static str,
    pub insert: &'static str,
    pub insert_email: &'static str,
    pub insert_member: &'static str,
    pub replace: &'static str,
    pub delete_emails: &'static str,
    pub delete_members: &'static str,
    pub delete: &'static str,
    pub lookup: &'static str,
    pub groups: &'static str,
    pub purge_emails: &'static str,
    pub purge_members: &'static str,
    pub purge_groups: &'static str,
    pub purge: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct After {
    pub key: i64,
    pub seq: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

pub type MailSearch =
    fn(&SearchQuery<MailTerm>, &str, After, i64) -> Result<Statement, SearchError>;
pub type DriveSearch =
    fn(&SearchQuery<DriveTerm>, &str, &str, i64, i64) -> Result<Statement, SearchError>;
pub type CalendarSearch =
    fn(&SearchQuery<CalendarTerm>, &str, Range, After, i64) -> Result<Statement, SearchError>;
pub type ContactSearch =
    fn(&SearchQuery<ContactTerm>, &str, &str, i64, i64) -> Result<Statement, SearchError>;

#[derive(Debug, Clone, Copy)]
pub struct SearchStatements {
    pub mail: MailSearch,
    pub drive: DriveSearch,
    pub calendar: CalendarSearch,
    pub contacts: ContactSearch,
}

#[derive(Debug, Clone, Copy)]
pub struct Statements {
    pub schema: SchemaStatements,
    pub migrations: Migrations,
    pub accounts: AccountStatements,
    pub oauth: OAuthStatements,
    pub subscriptions: SubscriptionStatements,
    pub changes: ChangeStatements,
    pub mail: MailStatements,
    pub drive: DriveStatements,
    pub calendar: CalendarStatements,
    pub contacts: ContactStatements,
    pub search: SearchStatements,
}
