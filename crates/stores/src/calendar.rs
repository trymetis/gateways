use metis_gateway_macros::DebugCustom;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::calendar::{
    Calendar, CalendarError, CalendarLink, CalendarTerm, Color, Event, EventDraft, EventGroup,
    EventPatch, EventTime, EventUid, LinkSecret, Reply, SeriesRef,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_contract::slug::Slug;
use metis_gateway_db::Sql;

use crate::ids;

#[derive(Clone, DebugCustom)]
#[debug(name_only)]
pub struct StoredCalendar {
    sql: Sql,
    platform: Arc<dyn Platform>,
}

impl StoredCalendar {
    #[must_use]
    pub fn new(sql: Sql, platform: Arc<dyn Platform>) -> Self {
        Self { sql, platform }
    }

    fn new_id(&self) -> Result<EventId, CalendarError> {
        let id = ids::uuid(self.platform.as_ref()).map_err(BackendError::new)?;
        Ok(EventId::try_from(id).map_err(BackendError::new)?)
    }
}

#[async_trait]
impl Calendar for StoredCalendar {
    async fn list(
        &self,
        account: &AccountId,
        from: Timestamp,
        to: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        self.sql
            .calendar()
            .list(account, from, to, cursor, limit)
            .await
    }

    async fn every(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        self.sql
            .calendar()
            .every(account, group, cursor, limit)
            .await
    }

    async fn get(&self, account: &AccountId, id: &EventId) -> Result<Event, CalendarError> {
        self.sql.calendar().get(account, id).await
    }

    async fn override_of(
        &self,
        account: &AccountId,
        series: &EventId,
        original_start: &EventTime,
    ) -> Result<Option<Event>, CalendarError> {
        self.sql
            .calendar()
            .override_of(account, series, original_start)
            .await
    }

    async fn overrides(
        &self,
        account: &AccountId,
        series: &[EventId],
    ) -> Result<Vec<SeriesRef>, CalendarError> {
        self.sql.calendar().overrides(account, series).await
    }

    async fn with_uid(
        &self,
        account: &AccountId,
        uid: &EventUid,
    ) -> Result<Vec<Event>, CalendarError> {
        self.sql.calendar().with_uid(account, uid).await
    }

    async fn replace(
        &self,
        account: &AccountId,
        id: &EventId,
        draft: EventDraft,
    ) -> Result<(), CalendarError> {
        self.sql
            .calendar()
            .replace(account, id, draft, self.platform.now())
            .await
    }

    async fn create(&self, account: &AccountId, draft: EventDraft) -> Result<Event, CalendarError> {
        let id = self.new_id()?;
        self.sql
            .calendar()
            .create(account, &id, draft, self.platform.now())
            .await
    }

    async fn update(
        &self,
        account: &AccountId,
        id: &EventId,
        patch: EventPatch,
    ) -> Result<Event, CalendarError> {
        self.sql
            .calendar()
            .update(account, id, patch, self.platform.now())
            .await
    }

    async fn delete(&self, account: &AccountId, id: &EventId) -> Result<(), CalendarError> {
        self.sql.calendar().delete(account, id).await
    }

    async fn respond(
        &self,
        account: &AccountId,
        id: &EventId,
        attendee: &EmailAddress,
        reply: Reply,
        at: Timestamp,
    ) -> Result<(), CalendarError> {
        self.sql
            .calendar()
            .respond(account, id, attendee, reply, at, self.platform.now())
            .await
    }

    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<CalendarTerm>,
        from: Timestamp,
        to: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        self.sql
            .calendar()
            .search(account, &query, from, to, cursor, limit)
            .await
    }

    async fn groups(&self, account: &AccountId) -> Result<Vec<EventGroup>, CalendarError> {
        self.sql.calendar().groups(account).await
    }

    async fn create_group(
        &self,
        account: &AccountId,
        group: EventGroup,
    ) -> Result<(), CalendarError> {
        self.sql.calendar().create_group(account, group).await
    }

    async fn update_group(
        &self,
        account: &AccountId,
        slug: &Slug,
        name: Option<ShortName>,
        color: Edit<Color>,
    ) -> Result<EventGroup, CalendarError> {
        self.sql
            .calendar()
            .update_group(account, slug, name, color)
            .await
    }

    async fn delete_group(
        &self,
        account: &AccountId,
        slug: &Slug,
    ) -> Result<Vec<EventId>, CalendarError> {
        self.sql
            .calendar()
            .delete_group(account, slug, self.platform.now())
            .await
    }

    async fn links(&self, account: &AccountId) -> Result<Vec<CalendarLink>, CalendarError> {
        self.sql.calendar().links(account).await
    }

    async fn linked(
        &self,
        secret: &LinkSecret,
    ) -> Result<Option<(AccountId, Option<Slug>)>, CalendarError> {
        self.sql.calendar().linked(secret).await
    }

    async fn create_link(
        &self,
        account: &AccountId,
        link: CalendarLink,
    ) -> Result<(), CalendarError> {
        self.sql.calendar().create_link(account, &link).await
    }

    async fn reset_link(
        &self,
        account: &AccountId,
        link: CalendarLink,
    ) -> Result<(), CalendarError> {
        self.sql.calendar().reset_link(account, &link).await
    }

    async fn delete_link(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
    ) -> Result<(), CalendarError> {
        self.sql.calendar().delete_link(account, group).await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), CalendarError> {
        self.sql.calendar().purge(account).await
    }
}

#[cfg(test)]
mod tests;
