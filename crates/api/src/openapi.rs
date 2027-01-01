use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::{
    account, admin, calendar, changes, contacts, discovery, drive, fonts, mail, notify, oauth,
    subscription,
};

#[derive(Debug)]
struct Security;

impl Modify for Security {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        for (name, description) in [
            ("admin", "The admin key, mgk_…"),
            ("account", "An account's access token, mga_…"),
        ] {
            let mut scheme = Http::new(HttpAuthScheme::Bearer);
            scheme.description = Some(description.to_owned());
            components.add_security_scheme(name, SecurityScheme::Http(scheme));
        }
        let mut client = Http::new(HttpAuthScheme::Bearer);
        client.description = Some(
            "A client token, mgc_…; the OAuth endpoints take the client id and secret instead"
                .to_owned(),
        );
        components.add_security_scheme("client", SecurityScheme::Http(client));
    }
}

pub const SPEC_VERSION: &str = "2.0.0-rc.6";

#[derive(Debug, OpenApi)]
#[openapi(
    info(
        title = "Metis gateway",
        version = SPEC_VERSION,
        description = "The /v2 contract every Metis gateway serves.",
        license(name = "AGPL-3.0-or-later", identifier = "AGPL-3.0-or-later"),
    ),
    modifiers(&Security),
    paths(
        discovery::health,
        discovery::capabilities,
        oauth::metadata,
        oauth::jwks,
        oauth::authorize,
        oauth::authorize_form,
        oauth::token_endpoint,
        oauth::revoke,
        oauth::password_page,
        oauth::set_password,
        fonts::font,
        account::get_account,
        account::patch_account,
        account::put_avatar,
        account::delete_avatar,
        admin::create_client,
        admin::patch_client,
        admin::list_clients,
        admin::delete_client,
        admin::create_account,
        admin::list_accounts,
        admin::update_account,
        admin::put_account_avatar,
        admin::delete_account_avatar,
        admin::sign_out_account,
        admin::create_account_token,
        admin::list_account_tokens,
        admin::revoke_account_token,
        admin::unlock_account,
        admin::issue_link,
        admin::delete_account,
        admin::restore_account,
        admin::purge_account,
        admin::account_usage,
        admin::status,
        subscription::create,
        subscription::list,
        subscription::renew,
        subscription::end,
        mail::list_messages,
        mail::list_ids,
        mail::lookup,
        mail::unread,
        mail::get_message,
        mail::patch_message,
        mail::batch_update,
        mail::delete_message,
        mail::delete_many,
        mail::restore,
        mail::raw,
        mail::headers,
        mail::attachment,
        mail::list_threads,
        mail::get_thread,
        mail::search,
        mail::create_draft,
        mail::replace_draft,
        mail::delete_draft,
        mail::send_draft,
        mail::send,
        mail::uploads::start_attachment_upload,
        mail::uploads::put_attachment_part,
        mail::uploads::complete_attachment_upload,
        mail::uploads::delete_attachment_upload,
        changes::mail_changes,
        drive::list_entries,
        drive::get_entry,
        drive::create_folder,
        drive::patch_entry,
        drive::copy_entry,
        drive::delete_entry,
        drive::trash_entry,
        drive::restore_entry,
        drive::list_trash,
        drive::empty_trash,
        drive::download,
        drive::content,
        drive::start_upload,
        drive::put_part,
        drive::complete_upload,
        drive::cancel_upload,
        drive::search,
        drive::quota,
        changes::drive_changes,
        calendar::list_events,
        calendar::create_event,
        calendar::get_event,
        calendar::patch_event,
        calendar::delete_event,
        calendar::import::import_event,
        calendar::respond,
        calendar::search,
        calendar::groups,
        calendar::create_group,
        calendar::update_group,
        calendar::delete_group,
        calendar::link::get_link,
        calendar::link::create_link,
        calendar::link::reset_link,
        calendar::link::delete_link,
        calendar::link::get_group_link,
        calendar::link::create_group_link,
        calendar::link::reset_group_link,
        calendar::link::delete_group_link,
        calendar::link::linked_calendar,
        changes::calendar_changes,
        contacts::list_cards,
        contacts::export,
        contacts::create_card,
        contacts::get_card,
        contacts::replace_card,
        contacts::delete_card,
        contacts::lookup,
        contacts::groups,
        contacts::create_group,
        contacts::rename_group,
        contacts::delete_group,
        contacts::search,
        changes::contacts_changes,
    ),
    components(schemas(notify::Notification))
)]
pub struct ApiDoc;

#[cfg(test)]
mod tests;
