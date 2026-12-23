use crate::database::Statement;
use crate::migrate::Component;
use crate::search::Search;

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub id: &'static str,
    pub component: Component,
    pub statements: &'static [&'static str],
}

impl Migration {
    #[must_use]
    pub const fn new(
        id: &'static str,
        component: Component,
        statements: &'static [&'static str],
    ) -> Self {
        Self {
            id,
            component,
            statements,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SchemaStatements {
    pub create: &'static str,
    pub applied: &'static str,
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
    pub clear_links_after: &'static str,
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
    pub clear_failing: &'static str,
    pub end_for_grant: &'static str,
    pub end_for_client: &'static str,
    pub end_for_account: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ChangeStatements {
    pub record: &'static str,
    pub since: &'static str,
    pub folder_before_trash: &'static str,
    pub purge: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct MailStatements {
    pub list: &'static str,
    pub ids: &'static str,
    pub lookup: &'static str,
    pub unread: &'static str,
    pub get: &'static str,
    pub thread_page: &'static str,
    pub thread_summaries: &'static str,
    pub thread_messages: &'static str,
    pub attachments: &'static str,
    pub attachments_of_many: &'static str,
    pub thread_of_key: &'static str,
    pub find_received: &'static str,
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
    pub keep_markers: &'static str,
    pub markers: &'static str,
    pub drop_markers: &'static str,
    pub purge_markers: &'static str,
    pub attachment: &'static str,
    pub add_delivered_to: &'static str,
    pub keep_delivery: &'static str,
    pub apply_delivery: &'static str,
    pub drop_delivery: &'static str,
    pub purge_deliveries: &'static str,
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
    pub overrides: &'static str,
    pub insert: &'static str,
    pub insert_attendee: &'static str,
    pub update: &'static str,
    pub delete_attendees: &'static str,
    pub delete_series_attendees: &'static str,
    pub delete_series: &'static str,
    pub respond: &'static str,
    pub touch: &'static str,
    pub move_overrides: &'static str,
    pub groups: &'static str,
    pub group: &'static str,
    pub insert_group: &'static str,
    pub update_group: &'static str,
    pub write_primary: &'static str,
    pub group_events: &'static str,
    pub clear_group: &'static str,
    pub delete_group: &'static str,
    pub purge_groups: &'static str,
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
    pub insert_group: &'static str,
    pub rename_group: &'static str,
    pub members: &'static str,
    pub leave_group: &'static str,
    pub clear_group: &'static str,
    pub delete_group: &'static str,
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

pub type Render = fn(&Search) -> Statement;

#[derive(Debug, Clone, Copy)]
pub struct Statements {
    pub schema: SchemaStatements,
    pub migrations: &'static [Migration],
    pub accounts: AccountStatements,
    pub oauth: OAuthStatements,
    pub subscriptions: SubscriptionStatements,
    pub changes: ChangeStatements,
    pub mail: MailStatements,
    pub drive: DriveStatements,
    pub calendar: CalendarStatements,
    pub contacts: ContactStatements,
    pub search: Render,
}
