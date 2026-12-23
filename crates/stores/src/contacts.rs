use metis_gateway_macros::DebugCustom;
use std::sync::Arc;

use async_trait::async_trait;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::contacts::{
    Contact, ContactCard, ContactTerm, Contacts, ContactsError, ETag, Group, LookupEmails,
};
use metis_gateway_contract::id::{AccountId, ContactId, GroupId};
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_db::Sql;

use crate::ids;

#[derive(Clone, DebugCustom)]
#[debug(name_only)]
pub struct StoredContacts {
    sql: Sql,
    platform: Arc<dyn Platform>,
}

impl StoredContacts {
    #[must_use]
    pub fn new(sql: Sql, platform: Arc<dyn Platform>) -> Self {
        Self { sql, platform }
    }

    fn new_id(&self) -> Result<ContactId, ContactsError> {
        let id = ids::uuid(self.platform.as_ref()).map_err(BackendError::new)?;
        Ok(ContactId::try_from(id).map_err(BackendError::new)?)
    }
}

#[async_trait]
impl Contacts for StoredContacts {
    async fn list(
        &self,
        account: &AccountId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError> {
        self.sql.contacts().list(account, cursor, limit).await
    }

    async fn get(&self, account: &AccountId, id: &ContactId) -> Result<Contact, ContactsError> {
        self.sql.contacts().get(account, id).await
    }

    async fn create(
        &self,
        account: &AccountId,
        card: ContactCard,
    ) -> Result<Contact, ContactsError> {
        let id = self.new_id()?;
        self.sql
            .contacts()
            .create(account, &id, card, self.platform.now())
            .await
    }

    async fn replace(
        &self,
        account: &AccountId,
        id: &ContactId,
        card: ContactCard,
        if_match: &ETag,
    ) -> Result<Contact, ContactsError> {
        self.sql
            .contacts()
            .replace(account, id, card, if_match, self.platform.now())
            .await
    }

    async fn delete(
        &self,
        account: &AccountId,
        id: &ContactId,
        if_match: &ETag,
    ) -> Result<(), ContactsError> {
        self.sql.contacts().delete(account, id, if_match).await
    }

    async fn lookup(
        &self,
        account: &AccountId,
        emails: &LookupEmails,
    ) -> Result<Vec<Contact>, ContactsError> {
        self.sql.contacts().lookup(account, emails).await
    }

    async fn groups(&self, account: &AccountId) -> Result<Vec<Group>, ContactsError> {
        self.sql.contacts().groups(account).await
    }

    async fn create_group(
        &self,
        account: &AccountId,
        name: ShortName,
    ) -> Result<Group, ContactsError> {
        let id = ids::uuid(self.platform.as_ref()).map_err(BackendError::new)?;
        let id = GroupId::try_from(id).map_err(BackendError::new)?;
        self.sql.contacts().create_group(account, &id, name).await
    }

    async fn rename_group(
        &self,
        account: &AccountId,
        id: &GroupId,
        name: ShortName,
    ) -> Result<Group, ContactsError> {
        self.sql.contacts().rename_group(account, id, name).await
    }

    async fn delete_group(
        &self,
        account: &AccountId,
        id: &GroupId,
    ) -> Result<Vec<ContactId>, ContactsError> {
        self.sql
            .contacts()
            .delete_group(account, id, self.platform.now())
            .await
    }

    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<ContactTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError> {
        self.sql
            .contacts()
            .search(account, &query, cursor, limit)
            .await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), ContactsError> {
        self.sql.contacts().purge(account).await
    }
}

#[cfg(test)]
mod tests;
