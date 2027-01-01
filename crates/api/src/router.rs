use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, FromRef, MatchedPath, Request, State};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use metis_gateway_contract::account::MAX_AVATAR_BYTES;
use metis_gateway_contract::calendar::Calendar;
use metis_gateway_contract::contacts::Contacts;
use metis_gateway_contract::drive::Drive;
use metis_gateway_contract::mail::Mail;
use metis_gateway_contract::meta::Resource;
use tracing::Instrument;

use crate::gateway::Gateway;
use crate::{
    account, admin, auth, calendar, changes, contacts, discovery, drive, fonts, mail, oauth,
    subscription,
};

async fn traced(State(gateway): State<Arc<Gateway>>, request: Request, next: Next) -> Response {
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |path| path.as_str().to_owned());
    let span = tracing::info_span!("request", method = %request.method(), route = %route);
    let started = gateway.platform.now();
    let response = next.run(request).instrument(span.clone()).await;
    let seconds = gateway.platform.now().duration_since(started).as_secs_f64();
    span.in_scope(|| {
        tracing::info!(status = response.status().as_u16(), seconds, "answered");
    });
    #[cfg(feature = "metrics")]
    crate::metrics::request(&route, response.status().as_u16(), seconds);
    response
}

fn common() -> Router<Arc<Gateway>> {
    Router::new()
        .route("/v2/health", get(discovery::health))
        .route("/v2/capabilities", get(discovery::capabilities))
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::metadata),
        )
        .route("/.well-known/jwks.json", get(oauth::jwks))
        .route(
            "/oauth/authorize",
            get(oauth::authorize).post(oauth::authorize_form),
        )
        .route("/oauth/token", post(oauth::token_endpoint))
        .route("/fonts/{file}", get(fonts::font))
        .route("/oauth/revoke", post(oauth::revoke))
        .route(
            "/account/password",
            get(oauth::password_page).post(oauth::set_password),
        )
        .route(
            "/v2/account",
            get(account::get_account).patch(account::patch_account),
        )
        .route(
            "/v2/account/avatar",
            put(account::put_avatar)
                .delete(account::delete_avatar)
                .layer(DefaultBodyLimit::max(MAX_AVATAR_BYTES)),
        )
        .route(
            "/v2/admin/clients",
            get(admin::list_clients).post(admin::create_client),
        )
        .route(
            "/v2/admin/clients/{id}",
            patch(admin::patch_client).delete(admin::delete_client),
        )
        .route(
            "/v2/admin/accounts",
            get(admin::list_accounts).post(admin::create_account),
        )
        .route(
            "/v2/admin/accounts/{name}",
            patch(admin::update_account).delete(admin::delete_account),
        )
        .route(
            "/v2/admin/accounts/{name}/avatar",
            put(admin::put_account_avatar)
                .delete(admin::delete_account_avatar)
                .layer(DefaultBodyLimit::max(MAX_AVATAR_BYTES)),
        )
        .route(
            "/v2/admin/accounts/{name}/sign-out",
            post(admin::sign_out_account),
        )
        .route(
            "/v2/admin/accounts/{name}/tokens",
            get(admin::list_account_tokens).post(admin::create_account_token),
        )
        .route(
            "/v2/admin/accounts/{name}/tokens/{id}",
            delete(admin::revoke_account_token),
        )
        .route(
            "/v2/admin/accounts/{name}/unlock",
            post(admin::unlock_account),
        )
        .route(
            "/v2/admin/accounts/{name}/restore",
            post(admin::restore_account),
        )
        .route("/v2/admin/accounts/{name}/usage", get(admin::account_usage))
        .route("/v2/admin/status", get(admin::status))
        .route("/v2/admin/accounts/{name}/link", post(admin::issue_link))
        .route(
            "/v2/admin/accounts/{name}/purge",
            post(admin::purge_account),
        )
        .route(
            "/v2/subscriptions",
            get(subscription::list).post(subscription::create),
        )
        .route(
            "/v2/subscriptions/{id}",
            patch(subscription::renew).delete(subscription::end),
        )
}

#[derive(Clone, FromRef)]
struct MailState {
    mail: Arc<dyn Mail>,
    gateway: Arc<Gateway>,
}

#[derive(Clone, FromRef)]
struct DriveState {
    drive: Arc<dyn Drive>,
    gateway: Arc<Gateway>,
}

#[derive(Clone, FromRef)]
struct CalendarState {
    calendar: Arc<dyn Calendar>,
    gateway: Arc<Gateway>,
}

#[derive(Clone, FromRef)]
struct ContactsState {
    contacts: Arc<dyn Contacts>,
    gateway: Arc<Gateway>,
}

fn scoped<S: Clone + Send + Sync + 'static>(
    routes: Router<S>,
    gateway: &Arc<Gateway>,
    resource: Resource,
    state: S,
) -> Router<Arc<Gateway>> {
    routes
        .route_layer(middleware::from_fn_with_state(
            (Arc::clone(gateway), resource),
            auth::scoped,
        ))
        .with_state(state)
}

fn mail_routes() -> Router<MailState> {
    Router::new()
        .route("/v2/mail/messages", get(mail::list_messages))
        .route("/v2/mail/messages/ids", get(mail::list_ids))
        .route("/v2/mail/messages/lookup", post(mail::lookup))
        .route("/v2/mail/unread", get(mail::unread))
        .route("/v2/mail/messages/batch", post(mail::batch_update))
        .route("/v2/mail/messages/delete", post(mail::delete_many))
        .route(
            "/v2/mail/messages/{id}",
            get(mail::get_message)
                .patch(mail::patch_message)
                .delete(mail::delete_message),
        )
        .route("/v2/mail/messages/{id}/restore", post(mail::restore))
        .route("/v2/mail/messages/{id}/raw", get(mail::raw))
        .route("/v2/mail/messages/{id}/headers", get(mail::headers))
        .route(
            "/v2/mail/messages/{id}/attachments/{aid}",
            get(mail::attachment),
        )
        .route("/v2/mail/threads", get(mail::list_threads))
        .route("/v2/mail/threads/{id}", get(mail::get_thread))
        .route("/v2/mail/search", post(mail::search))
        .route("/v2/mail/drafts", post(mail::create_draft))
        .route(
            "/v2/mail/drafts/{id}",
            put(mail::replace_draft).delete(mail::delete_draft),
        )
        .route("/v2/mail/drafts/{id}/send", post(mail::send_draft))
        .route("/v2/mail/send", post(mail::send))
        .route(
            "/v2/mail/uploads",
            post(mail::uploads::start_attachment_upload),
        )
        .route(
            "/v2/mail/uploads/{id}",
            delete(mail::uploads::delete_attachment_upload),
        )
        .route(
            "/v2/mail/uploads/{id}/parts/{n}",
            put(mail::uploads::put_attachment_part),
        )
        .route(
            "/v2/mail/uploads/{id}/complete",
            post(mail::uploads::complete_attachment_upload),
        )
        .route("/v2/mail/changes", get(changes::mail_changes))
}

fn drive_routes() -> Router<DriveState> {
    Router::new()
        .route("/v2/drive/entries", get(drive::list_entries))
        .route(
            "/v2/drive/entries/{id}",
            get(drive::get_entry)
                .patch(drive::patch_entry)
                .delete(drive::delete_entry),
        )
        .route("/v2/drive/entries/{id}/copy", post(drive::copy_entry))
        .route("/v2/drive/entries/{id}/download", get(drive::download))
        .route("/v2/drive/entries/{id}/content", get(drive::content))
        .route("/v2/drive/entries/{id}/trash", post(drive::trash_entry))
        .route("/v2/drive/entries/{id}/restore", post(drive::restore_entry))
        .route(
            "/v2/drive/trash",
            get(drive::list_trash).delete(drive::empty_trash),
        )
        .route("/v2/drive/folders", post(drive::create_folder))
        .route("/v2/drive/uploads", post(drive::start_upload))
        .route("/v2/drive/uploads/{id}", delete(drive::cancel_upload))
        .route("/v2/drive/uploads/{id}/parts/{n}", put(drive::put_part))
        .route(
            "/v2/drive/uploads/{id}/complete",
            post(drive::complete_upload),
        )
        .route("/v2/drive/search", post(drive::search))
        .route("/v2/drive/quota", get(drive::quota))
        .route("/v2/drive/changes", get(changes::drive_changes))
}

fn calendar_routes() -> Router<CalendarState> {
    Router::new()
        .route(
            "/v2/calendar/events",
            get(calendar::list_events).post(calendar::create_event),
        )
        .route(
            "/v2/calendar/events/{id}",
            get(calendar::get_event)
                .patch(calendar::patch_event)
                .delete(calendar::delete_event),
        )
        .route(
            "/v2/calendar/events/import",
            post(calendar::import::import_event)
                .layer(DefaultBodyLimit::max(calendar::import::MAX_BYTES)),
        )
        .route("/v2/calendar/events/{id}/respond", post(calendar::respond))
        .route(
            "/v2/calendar/groups",
            get(calendar::groups).post(calendar::create_group),
        )
        .route(
            "/v2/calendar/groups/{slug}",
            patch(calendar::update_group).delete(calendar::delete_group),
        )
        .route(
            "/v2/calendar/groups/{slug}/link",
            get(calendar::link::get_group_link)
                .post(calendar::link::create_group_link)
                .put(calendar::link::reset_group_link)
                .delete(calendar::link::delete_group_link),
        )
        .route(
            "/v2/calendar/link",
            get(calendar::link::get_link)
                .post(calendar::link::create_link)
                .put(calendar::link::reset_link)
                .delete(calendar::link::delete_link),
        )
        .route("/v2/calendar/search", post(calendar::search))
        .route("/v2/calendar/changes", get(changes::calendar_changes))
}

fn contacts_routes() -> Router<ContactsState> {
    Router::new()
        .route(
            "/v2/contacts/cards",
            get(contacts::list_cards).post(contacts::create_card),
        )
        .route(
            "/v2/contacts/cards/{id}",
            get(contacts::get_card)
                .put(contacts::replace_card)
                .delete(contacts::delete_card),
        )
        .route("/v2/contacts/export", get(contacts::export))
        .route("/v2/contacts/lookup", post(contacts::lookup))
        .route(
            "/v2/contacts/groups",
            get(contacts::groups).post(contacts::create_group),
        )
        .route(
            "/v2/contacts/groups/{id}",
            patch(contacts::rename_group).delete(contacts::delete_group),
        )
        .route("/v2/contacts/search", post(contacts::search))
        .route("/v2/contacts/changes", get(changes::contacts_changes))
}

pub fn build_router(gateway: Arc<Gateway>) -> Router {
    let mut router = common();
    if let Some(mail) = &gateway.mail {
        let state = MailState {
            mail: Arc::clone(mail),
            gateway: Arc::clone(&gateway),
        };
        router = router.merge(scoped(mail_routes(), &gateway, Resource::Mail, state));
    }
    if let Some(drive) = &gateway.drive {
        let state = DriveState {
            drive: Arc::clone(drive),
            gateway: Arc::clone(&gateway),
        };
        router = router.merge(scoped(drive_routes(), &gateway, Resource::Drive, state));
    }
    if let Some(calendar) = &gateway.calendar {
        let state = CalendarState {
            calendar: Arc::clone(calendar),
            gateway: Arc::clone(&gateway),
        };
        let linked = Router::new()
            .route("/calendar/{file}", get(calendar::link::linked_calendar))
            .with_state(state.clone());
        router = router.merge(linked);
        router = router.merge(scoped(
            calendar_routes(),
            &gateway,
            Resource::Calendar,
            state,
        ));
    }
    if let Some(contacts) = &gateway.contacts {
        let state = ContactsState {
            contacts: Arc::clone(contacts),
            gateway: Arc::clone(&gateway),
        };
        router = router.merge(scoped(
            contacts_routes(),
            &gateway,
            Resource::Contacts,
            state,
        ));
    }
    let limit = gateway.settings.max_body_bytes;
    router
        .layer(middleware::from_fn_with_state(Arc::clone(&gateway), traced))
        .layer(DefaultBodyLimit::max(limit))
        .with_state(gateway)
}

#[cfg(test)]
mod tests;
