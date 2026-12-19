use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use async_trait::async_trait;
use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::account::{
    AccountIdentity, AccountName, AccountProfile, AccountSummary, AccountsError, Avatar,
    CredentialStamp, DisplayName, Password,
};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::{
    OutboundRequest, OutboundResponse, Platform, PlatformError, Task,
};

use crate::hasher::{PasswordHash, PasswordHasher};
use crate::store::{AccountStore, Credentials, NewAccount, NewPassword, Secret};

pub fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

pub struct FakePlatform {
    now: Mutex<Timestamp>,
    counter: AtomicU8,
}

impl fmt::Debug for FakePlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakePlatform").finish_non_exhaustive()
    }
}

impl FakePlatform {
    pub fn new(now: Timestamp) -> Self {
        Self {
            now: Mutex::new(now),
            counter: AtomicU8::new(1),
        }
    }

    pub fn advance(&self, by: SignedDuration) {
        let mut now = self.now.lock().unwrap();
        *now = now.checked_add(by).unwrap();
    }
}

#[async_trait]
impl Platform for FakePlatform {
    fn now(&self) -> Timestamp {
        *self.now.lock().unwrap()
    }

    fn fill_random(&self, buffer: &mut [u8]) -> Result<(), PlatformError> {
        for byte in buffer {
            *byte = self.counter.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    async fn post(&self, _: OutboundRequest) -> Result<OutboundResponse, PlatformError> {
        Ok(OutboundResponse { status: 204 })
    }

    fn defer(&self, _: Task) {}
}

#[derive(Debug, Default)]
pub struct FakeHasher {
    hashes: AtomicUsize,
}

impl FakeHasher {
    pub fn hashes(&self) -> usize {
        self.hashes.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl PasswordHasher for FakeHasher {
    async fn hash(&self, password: &Password) -> Result<PasswordHash, BackendError> {
        self.hashes.fetch_add(1, Ordering::Relaxed);
        Ok(PasswordHash::new(format!("$kiln${}", password.expose())))
    }

    async fn verify(
        &self,
        password: &Password,
        stored: &PasswordHash,
    ) -> Result<bool, BackendError> {
        Ok(stored.as_str() == format!("$kiln${}", password.expose()))
    }
}

#[derive(Debug, Clone)]
pub struct Record {
    pub identity: AccountIdentity,
    pub password: Option<PasswordHash>,
    pub recovery: Vec<TokenHash>,
    pub links: Vec<(TokenHash, Timestamp)>,
    pub deleted: bool,
    pub failures: u32,
    pub refused_until: Option<Timestamp>,
    pub stamp: CredentialStamp,
    pub avatar: Option<Avatar>,
    pub created_at: Timestamp,
}

#[derive(Debug, Default)]
pub struct FakeStore {
    records: Mutex<Vec<Record>>,
}

impl FakeStore {
    pub fn record(&self, name: &str) -> Record {
        self.records
            .lock()
            .unwrap()
            .iter()
            .find(|record| record.identity.name.as_str() == name)
            .cloned()
            .unwrap()
    }

    fn with_name<R>(
        &self,
        name: &AccountName,
        work: impl FnOnce(&mut Record) -> Result<R, AccountsError>,
    ) -> Result<R, AccountsError> {
        self.records
            .lock()
            .unwrap()
            .iter_mut()
            .find(|record| &record.identity.name == name)
            .map_or(Err(AccountsError::NotFound), work)
    }

    fn with_id<R>(
        &self,
        account: &AccountId,
        work: impl FnOnce(&mut Record) -> R,
    ) -> Result<R, AccountsError> {
        self.records
            .lock()
            .unwrap()
            .iter_mut()
            .find(|record| &record.identity.id == account)
            .map(work)
            .ok_or(AccountsError::NotFound)
    }
}

#[async_trait]
impl AccountStore for FakeStore {
    async fn create(&self, account: NewAccount) -> Result<(), AccountsError> {
        let record = Record {
            password: account
                .password
                .as_ref()
                .map(|password| password.hash.clone()),
            recovery: account
                .password
                .map_or_default(|password| password.recovery.to_vec()),
            identity: account.identity,
            links: Vec::new(),
            deleted: false,
            failures: 0,
            refused_until: None,
            stamp: account.stamp,
            avatar: None,
            created_at: account.created_at,
        };
        let mut records = self.records.lock().unwrap();
        if records
            .iter()
            .any(|existing| existing.identity.name == record.identity.name)
        {
            return Err(AccountsError::AlreadyExists);
        }
        records.push(record);
        drop(records);
        Ok(())
    }

    async fn list(&self) -> Result<Vec<AccountSummary>, AccountsError> {
        Ok(self
            .records
            .lock()
            .unwrap()
            .iter()
            .map(|record| AccountSummary {
                identity: record.identity.clone(),
                deleted: record.deleted,
                created_at: record.created_at,
            })
            .collect())
    }

    async fn find(&self, name: &AccountName) -> Result<Option<AccountId>, AccountsError> {
        Ok(self
            .records
            .lock()
            .unwrap()
            .iter()
            .find(|record| &record.identity.name == name)
            .map(|record| record.identity.id.clone()))
    }

    async fn credentials(&self, name: &AccountName) -> Result<Option<Credentials>, AccountsError> {
        Ok(self
            .records
            .lock()
            .unwrap()
            .iter()
            .find(|record| &record.identity.name == name)
            .map(|record| Credentials {
                account: record.identity.id.clone(),
                password: record.password.clone(),
                deleted: record.deleted,
                failures: record.failures,
                refused_until: record.refused_until,
            }))
    }

    async fn count_failure(&self, account: &AccountId) -> Result<u32, AccountsError> {
        self.with_id(account, |record| {
            record.failures += 1;
            record.failures
        })
    }

    async fn refuse_until(
        &self,
        account: &AccountId,
        until: Timestamp,
    ) -> Result<(), AccountsError> {
        self.with_id(account, |record| {
            record.refused_until = Some(until);
        })
    }

    async fn clear_failures(&self, account: &AccountId) -> Result<(), AccountsError> {
        self.with_id(account, |record| {
            record.failures = 0;
            record.refused_until = None;
        })
    }

    async fn replace_password(
        &self,
        account: &AccountId,
        secret: Secret,
        now: Timestamp,
        password: NewPassword,
        stamp: CredentialStamp,
    ) -> Result<bool, AccountsError> {
        self.with_id(account, |record| {
            let accepted = match secret {
                Secret::Link(link) => {
                    let found = record
                        .links
                        .iter()
                        .position(|(hash, expires_at)| *hash == link && *expires_at > now);
                    found.map(|index| record.links.remove(index)).is_some()
                }
                Secret::Recovery(code) => record.recovery.contains(&code),
            };
            if accepted {
                record.password = Some(password.hash);
                record.recovery = password.recovery.to_vec();
                record.stamp = stamp;
            }
            accepted
        })
    }

    async fn add_link(
        &self,
        name: &AccountName,
        link: TokenHash,
        expires_at: Timestamp,
    ) -> Result<(), AccountsError> {
        self.with_name(name, |record| {
            if record.deleted {
                return Err(AccountsError::Deleted);
            }
            record.links.push((link, expires_at));
            Ok(())
        })
    }

    async fn delete(
        &self,
        name: &AccountName,
        stamp: CredentialStamp,
    ) -> Result<AccountId, AccountsError> {
        self.with_name(name, |record| {
            if record.deleted {
                return Err(AccountsError::Deleted);
            }
            record.deleted = true;
            record.stamp = stamp;
            Ok(record.identity.id.clone())
        })
    }

    async fn purge(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        let mut records = self.records.lock().unwrap();
        let index = records
            .iter()
            .position(|record| &record.identity.name == name)
            .ok_or(AccountsError::NotFound)?;
        if !records[index].deleted {
            return Err(AccountsError::NotDeleted);
        }
        Ok(records.remove(index).identity.id)
    }

    async fn profile(&self, account: &AccountId) -> Result<AccountProfile, AccountsError> {
        self.with_id(account, |record| AccountProfile {
            identity: record.identity.clone(),
            avatar: record.avatar.clone(),
            credential_stamp: record.stamp.clone(),
        })
    }

    async fn set_display_name(
        &self,
        account: &AccountId,
        display_name: Option<DisplayName>,
    ) -> Result<(), AccountsError> {
        self.with_id(account, |record| {
            record.identity.display_name = display_name;
        })
    }

    async fn set_avatar(&self, account: &AccountId, avatar: Avatar) -> Result<(), AccountsError> {
        self.with_id(account, |record| {
            record.avatar = Some(avatar);
        })
    }

    async fn clear_avatar(&self, account: &AccountId) -> Result<(), AccountsError> {
        self.with_id(account, |record| {
            record.avatar = None;
        })
    }
}
