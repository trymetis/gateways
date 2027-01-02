use metis_gateway_macros::DebugCustom;
use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use futures_executor::block_on;
use futures_util::StreamExt;
use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::account::{
    AccountCreated, AccountIdentity, AccountName, AccountProfile, AccountSummary, Accounts,
    AccountsError, Avatar, CredentialStamp, DisplayName, IssuedLink, LinkToken, Password,
    PasswordToken, RECOVERY_CODE_COUNT, RecoveryCode, RecoveryCodes,
};
use metis_gateway_contract::address::{Domain, EmailAddress};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::{Blob, Body};
use metis_gateway_contract::calendar::{
    Calendar, CalendarError, CalendarLink, CalendarTerm, Color, Event, EventDraft, EventGroup,
    EventPatch, EventTime, EventUid, LinkSecret, PRIMARY_GROUP, Reply, SeriesRef,
};
use metis_gateway_contract::change::{Change, ChangeLog, ChangeLogError, ItemChange, LocatedKind};
use metis_gateway_contract::contacts::{
    Contact, ContactCard, ContactTerm, Contacts, ContactsError, ETag, Group, LookupEmails,
};
use metis_gateway_contract::drive::{
    DownloadTarget, Drive, DriveError, DriveTerm, Entry, EntryKind, EntryName, EntryUpdate,
    NewUpload, Quota, RestoredEntry, Transfer, UpdatedEntry,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{
    AccountId, AccountTokenId, AttachmentId, ClientId, ContactId, EntryId, EventId, GrantId,
    GroupId, MessageId, SubscriptionId, ThreadId, UploadId,
};
use metis_gateway_contract::mail::{
    DeletedMarker, Flags, Folder, HeaderName, Mail, MailError, MailTerm, Message, MessageFolder,
    MessageHeader, MessageIds, MessageSummary, NewAttachmentUpload, Placement, Sent,
    StoredAttachment, Thread, ThreadSummary, UploadedAttachment, parse_mail,
};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::oauth::{
    Access, AccountToken, AuthorizationCode, Client, ClientAccess, ClientToken, Grant, OAuthStore,
    OAuthStoreError, REFRESH_GRACE_SECONDS, Refreshed, ScopeSet, TokenHash, TokenPair,
};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::{
    OutboundRequest, OutboundResponse, Platform, PlatformError, Task,
};
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_contract::slug::{Slug, SlugError, Slugger};
use metis_gateway_contract::subscription::{
    Subscription, SubscriptionError, SubscriptionStore, SubscriptionTarget,
};
use metis_gateway_contract::upload::{Upload, UploadTarget};

use crate::gateway::Gateway;
use crate::settings::{EmptyTrashDays, Settings, SigningKeys, TokenKey};
use crate::token;

pub const DOMAIN: &str = "quillfeather.org";
pub const LARGEST_ATTACHMENT: u64 = 4096;
pub const LARGEST_MESSAGE: u64 = 5606;
pub const PUBLIC_URL: &str = "https://gw.quillfeather.org";
pub const ADMIN_KEY: &str = "mgk_kiln-ledger-admin";
pub const SEED: [u8; 32] = [
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

pub fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

pub fn id<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: fmt::Debug,
{
    text.parse().unwrap()
}

pub fn body_of(bytes: Bytes) -> Body {
    Box::pin(futures_util::stream::once(async move { Ok(bytes) }))
}

fn page<T>(items: Vec<T>) -> Page<T> {
    Page { items, next: None }
}

#[derive(DebugCustom)]
#[debug(name_only)]
pub struct FakePlatform {
    now: Mutex<Timestamp>,
    counter: AtomicU64,
    answers: Mutex<VecDeque<Result<u16, PlatformError>>>,
    posts: Mutex<Vec<OutboundRequest>>,
    deferred: Mutex<Vec<Task>>,
}

impl FakePlatform {
    pub fn new(now: Timestamp) -> Self {
        Self {
            now: Mutex::new(now),
            counter: AtomicU64::new(1),
            answers: Mutex::new(VecDeque::new()),
            posts: Mutex::new(Vec::new()),
            deferred: Mutex::new(Vec::new()),
        }
    }

    pub fn advance(&self, by: SignedDuration) {
        let mut now = self.now.lock().unwrap();
        *now = now.checked_add(by).unwrap();
    }

    pub fn answer(&self, outcome: Result<u16, PlatformError>) {
        self.answers.lock().unwrap().push_back(outcome);
    }

    pub fn posts(&self) -> Vec<OutboundRequest> {
        self.posts.lock().unwrap().clone()
    }

    pub fn run_deferred(&self) {
        let tasks: Vec<Task> = std::mem::take(&mut *self.deferred.lock().unwrap());
        for task in tasks {
            block_on(task);
        }
    }
}

#[async_trait]
impl Platform for FakePlatform {
    fn now(&self) -> Timestamp {
        *self.now.lock().unwrap()
    }

    fn fill_random(&self, buffer: &mut [u8]) -> Result<(), PlatformError> {
        let value = self.counter.fetch_add(1, Ordering::SeqCst).to_le_bytes();
        for (index, byte) in buffer.iter_mut().enumerate() {
            *byte = value.get(index % value.len()).copied().unwrap_or(0);
        }
        Ok(())
    }

    async fn post(&self, request: OutboundRequest) -> Result<OutboundResponse, PlatformError> {
        self.posts.lock().unwrap().push(request);
        let outcome = self.answers.lock().unwrap().pop_front().unwrap_or(Ok(200));
        outcome.map(|status| OutboundResponse { status })
    }

    fn defer(&self, task: Task) {
        self.deferred.lock().unwrap().push(task);
    }
}

#[derive(Debug, Clone)]
struct AccountRecord {
    identity: AccountIdentity,
    password: Option<String>,
    codes: Vec<RecoveryCode>,
    links: Vec<LinkToken>,
    deleted: bool,
    avatar: Option<Avatar>,
    stamp: u8,
}

#[derive(Debug, Default)]
pub struct FakeAccounts {
    records: Mutex<Vec<AccountRecord>>,
    issued: AtomicU64,
    throttled: Mutex<Option<Timestamp>>,
}

fn codes(seed: u8) -> RecoveryCodes {
    let mut index = 0_u8;
    RecoveryCodes::new([(); RECOVERY_CODE_COUNT].map(|()| {
        index += 1;
        RecoveryCode::from_random([seed, index, 3, 4, 5, 6, 7, 8])
    }))
}

impl FakeAccounts {
    fn with<R>(&self, work: impl FnOnce(&mut Vec<AccountRecord>) -> R) -> R {
        work(&mut self.records.lock().unwrap())
    }

    pub fn add(&self, name: &str, display_name: Option<&str>, password: Option<&str>) -> AccountId {
        let account: AccountId = id(&format!("account-{name}"));
        self.with(|records| {
            records.push(AccountRecord {
                identity: AccountIdentity {
                    id: account.clone(),
                    name: id(name),
                    display_name: display_name.map(id),
                },
                password: password.map(str::to_owned),
                codes: codes(1).codes().to_vec(),
                links: Vec::new(),
                deleted: false,
                avatar: None,
                stamp: 1,
            });
        });
        account
    }

    pub fn change_password(&self, account: &AccountId, password: &str) {
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.id == account)
                .unwrap();
            record.password = Some(password.to_owned());
            record.stamp += 1;
        });
    }

    pub fn throttle_until(&self, until: Timestamp) {
        *self.throttled.lock().unwrap() = Some(until);
    }

    fn refuse_while_throttled(&self) -> Result<(), AccountsError> {
        self.throttled
            .lock()
            .unwrap()
            .map_or(Ok(()), |until| Err(AccountsError::Throttled { until }))
    }

    pub fn mark_deleted(&self, account: &AccountId) {
        self.with(|records| {
            records
                .iter_mut()
                .filter(|record| &record.identity.id == account)
                .for_each(|record| record.deleted = true);
        });
    }
}

#[async_trait]
impl Accounts for FakeAccounts {
    async fn create(
        &self,
        name: AccountName,
        display_name: Option<DisplayName>,
        password: Option<Password>,
    ) -> Result<AccountCreated, AccountsError> {
        self.with(|records| {
            if records.iter().any(|record| record.identity.name == name) {
                return Err(AccountsError::AlreadyExists);
            }
            let identity = AccountIdentity {
                id: id(&format!("account-{name}")),
                name,
                display_name,
            };
            let recovery_codes = password.as_ref().map(|_| codes(9));
            records.push(AccountRecord {
                identity: identity.clone(),
                password: password.map(|password| password.expose().to_owned()),
                codes: recovery_codes
                    .as_ref()
                    .map_or_default(|codes| codes.codes().to_vec()),
                links: Vec::new(),
                deleted: false,
                avatar: None,
                stamp: 1,
            });
            Ok(AccountCreated {
                identity,
                recovery_codes,
            })
        })
    }

    async fn list(&self) -> Result<Vec<AccountSummary>, AccountsError> {
        Ok(self.with(|records| {
            records
                .iter()
                .map(|record| AccountSummary {
                    identity: record.identity.clone(),
                    deleted: record.deleted,
                    created_at: at("2026-02-03T04:05:06Z"),
                })
                .collect()
        }))
    }

    async fn find(&self, name: &AccountName) -> Result<Option<AccountId>, AccountsError> {
        Ok(self.with(|records| {
            records
                .iter()
                .find(|record| &record.identity.name == name)
                .map(|record| record.identity.id.clone())
        }))
    }

    async fn delete(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.name == name)
                .ok_or(AccountsError::NotFound)?;
            record.deleted = true;
            Ok(record.identity.id.clone())
        })
    }

    async fn restore(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.name == name)
                .ok_or(AccountsError::NotFound)?;
            if !record.deleted {
                return Err(AccountsError::NotDeleted);
            }
            record.deleted = false;
            Ok(record.identity.id.clone())
        })
    }

    async fn unlock(&self, _: &AccountId) -> Result<(), AccountsError> {
        *self.throttled.lock().unwrap() = None;
        Ok(())
    }

    async fn purge(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        self.with(|records| {
            let index = records
                .iter()
                .position(|record| &record.identity.name == name)
                .ok_or(AccountsError::NotFound)?;
            if !records.get(index).is_some_and(|record| record.deleted) {
                return Err(AccountsError::NotDeleted);
            }
            Ok(records.remove(index).identity.id)
        })
    }

    async fn issue_link(&self, name: &AccountName) -> Result<IssuedLink, AccountsError> {
        let byte = u8::try_from(self.issued.fetch_add(1, Ordering::SeqCst) % 200).unwrap();
        let token = LinkToken::from_random([byte.wrapping_add(40); 32]);
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.name == name)
                .ok_or(AccountsError::NotFound)?;
            record.links.push(token.clone());
            Ok(IssuedLink {
                token,
                expires_at: at("2026-03-10T11:00:00Z"),
            })
        })
    }

    async fn sign_in(
        &self,
        name: &AccountName,
        password: &Password,
    ) -> Result<AccountId, AccountsError> {
        self.refuse_while_throttled()?;
        self.with(|records| {
            let record = records
                .iter()
                .find(|record| &record.identity.name == name)
                .ok_or(AccountsError::WrongPassword)?;
            if record.deleted {
                return Err(AccountsError::Deleted);
            }
            if record.password.as_deref() == Some(password.expose()) {
                Ok(record.identity.id.clone())
            } else {
                Err(AccountsError::WrongPassword)
            }
        })
    }

    async fn set_password(
        &self,
        name: &AccountName,
        presented: &PasswordToken,
        password: Password,
    ) -> Result<RecoveryCodes, AccountsError> {
        self.refuse_while_throttled()?;
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.name == name)
                .ok_or(AccountsError::InvalidToken)?;
            let accepted = match presented {
                PasswordToken::Link(link) => record.links.contains(link),
                PasswordToken::Recovery(code) => record.codes.contains(code),
            };
            if !accepted {
                return Err(AccountsError::InvalidToken);
            }
            record.stamp += 1;
            record.password = Some(password.expose().to_owned());
            record.links.clear();
            let fresh = codes(record.stamp);
            record.codes = fresh.codes().to_vec();
            Ok(fresh)
        })
    }

    async fn profile(&self, account: &AccountId) -> Result<AccountProfile, AccountsError> {
        self.with(|records| {
            let record = records
                .iter()
                .find(|record| &record.identity.id == account)
                .ok_or(AccountsError::NotFound)?;
            if record.deleted {
                return Err(AccountsError::Deleted);
            }
            Ok(AccountProfile {
                identity: record.identity.clone(),
                avatar: record.avatar.clone(),
                credential_stamp: CredentialStamp::new([record.stamp; 32]),
            })
        })
    }

    async fn set_display_name(
        &self,
        account: &AccountId,
        display_name: Option<DisplayName>,
    ) -> Result<(), AccountsError> {
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.id == account)
                .ok_or(AccountsError::NotFound)?;
            record.identity.display_name = display_name;
            Ok(())
        })
    }

    async fn set_avatar(&self, account: &AccountId, avatar: Avatar) -> Result<(), AccountsError> {
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.id == account)
                .ok_or(AccountsError::NotFound)?;
            record.avatar = Some(avatar);
            Ok(())
        })
    }

    async fn clear_avatar(&self, account: &AccountId) -> Result<(), AccountsError> {
        self.with(|records| {
            let record = records
                .iter_mut()
                .find(|record| &record.identity.id == account)
                .ok_or(AccountsError::NotFound)?;
            record.avatar = None;
            Ok(())
        })
    }
}

#[derive(Debug, Clone)]
struct RefreshRecord {
    token: TokenHash,
    grant: GrantId,
    replaced: Option<(Timestamp, TokenPair)>,
}

#[derive(Debug, Default)]
struct OAuthState {
    clients: Vec<Client>,
    codes: Vec<AuthorizationCode>,
    grants: Vec<Grant>,
    access: Vec<(TokenHash, GrantId, Timestamp)>,
    refresh: Vec<RefreshRecord>,
    client_tokens: Vec<ClientToken>,
    account_tokens: Vec<AccountToken>,
    unreachable: bool,
}

impl OAuthState {
    fn store_pair(&mut self, grant: &GrantId, tokens: &TokenPair) {
        self.access
            .push((tokens.access, grant.clone(), tokens.access_expires_at));
        self.refresh.push(RefreshRecord {
            token: tokens.refresh,
            grant: grant.clone(),
            replaced: None,
        });
    }

    fn access_of(&self, token: &TokenHash) -> Option<Access> {
        let (_, grant, expires_at) = self.access.iter().find(|(hash, ..)| hash == token)?;
        let found = self
            .grants
            .iter()
            .find(|candidate| &candidate.id == grant)?;
        Some(Access {
            grant: grant.clone(),
            authorization: found.authorization.clone(),
            expires_at: *expires_at,
        })
    }

    fn drop_grant(&mut self, grant: &GrantId) {
        self.grants.retain(|candidate| &candidate.id != grant);
        self.access.retain(|(_, owner, _)| owner != grant);
        self.refresh.retain(|record| &record.grant != grant);
    }
}

#[derive(Debug, Default)]
pub struct FakeOAuth {
    state: Mutex<OAuthState>,
}

impl FakeOAuth {
    pub fn go_down(&self) {
        self.with(|state| state.unreachable = true);
    }

    fn with<R>(&self, work: impl FnOnce(&mut OAuthState) -> R) -> R {
        work(&mut self.state.lock().unwrap())
    }

    pub fn grants(&self) -> Vec<Grant> {
        self.with(|state| state.grants.clone())
    }

    pub fn issue_access(&self, client: &ClientId, account: &AccountId, scopes: &str, token: &str) {
        self.with(|state| {
            let grant: GrantId = id(&format!("grant-{account}-{client}"));
            state.grants.push(Grant {
                id: grant.clone(),
                authorization: metis_gateway_contract::oauth::Authorization {
                    client: client.clone(),
                    account: account.clone(),
                    scopes: scopes.parse().unwrap(),
                },
                account_token: None,
                created_at: at("2026-03-01T00:00:00Z"),
            });
            state
                .access
                .push((token::hash(token), grant, at("2099-01-01T00:00:00Z")));
        });
    }

    pub fn issue_client_token(&self, client: &ClientId, token: &str) {
        self.with(|state| {
            state.client_tokens.push(ClientToken {
                token: token::hash(token),
                access: ClientAccess {
                    client: client.clone(),
                    expires_at: at("2099-01-01T00:00:00Z"),
                },
            });
        });
    }
}

#[async_trait]
impl OAuthStore for FakeOAuth {
    async fn create_client(&self, client: Client) -> Result<(), OAuthStoreError> {
        self.with(|state| {
            if state
                .clients
                .iter()
                .any(|existing| existing.id == client.id)
            {
                return Err(OAuthStoreError::ClientExists);
            }
            state.clients.push(client);
            Ok(())
        })
    }

    async fn client(&self, client: &ClientId) -> Result<Option<Client>, OAuthStoreError> {
        Ok(self.with(|state| {
            state
                .clients
                .iter()
                .find(|existing| &existing.id == client)
                .cloned()
        }))
    }

    async fn clients(&self) -> Result<Vec<Client>, OAuthStoreError> {
        Ok(self.with(|state| state.clients.clone()))
    }

    async fn update_client(&self, client: Client) -> Result<(), OAuthStoreError> {
        self.with(|state| {
            let slot = state
                .clients
                .iter_mut()
                .find(|existing| existing.id == client.id)
                .ok_or(OAuthStoreError::ClientNotFound)?;
            *slot = client;
            Ok(())
        })
    }

    async fn delete_client(&self, client: &ClientId) -> Result<(), OAuthStoreError> {
        self.with(|state| {
            let before = state.clients.len();
            state.clients.retain(|existing| &existing.id != client);
            if state.clients.len() == before {
                return Err(OAuthStoreError::ClientNotFound);
            }
            let gone: Vec<GrantId> = state
                .grants
                .iter()
                .filter(|grant| &grant.authorization.client == client)
                .map(|grant| grant.id.clone())
                .collect();
            for grant in &gone {
                state.drop_grant(grant);
            }
            Ok(())
        })
    }

    async fn save_code(&self, code: AuthorizationCode) -> Result<(), OAuthStoreError> {
        self.with(|state| state.codes.push(code));
        Ok(())
    }

    async fn take_code(
        &self,
        code: &TokenHash,
    ) -> Result<Option<AuthorizationCode>, OAuthStoreError> {
        Ok(self.with(|state| {
            let index = state.codes.iter().position(|saved| &saved.code == code)?;
            Some(state.codes.remove(index))
        }))
    }

    async fn create_grant(&self, grant: Grant, tokens: TokenPair) -> Result<(), OAuthStoreError> {
        self.with(|state| {
            state.store_pair(&grant.id, &tokens);
            state.grants.push(grant);
        });
        Ok(())
    }

    async fn extend_grant(
        &self,
        grant: &GrantId,
        scopes: ScopeSet,
        account_token: Option<&AccountTokenId>,
        tokens: TokenPair,
    ) -> Result<(), OAuthStoreError> {
        self.with(|state| {
            let found = state
                .grants
                .iter_mut()
                .find(|candidate| &candidate.id == grant)
                .ok_or(OAuthStoreError::GrantNotFound)?;
            found.authorization.scopes = scopes;
            if let Some(account_token) = account_token {
                found.account_token = Some(account_token.clone());
            }
            state.store_pair(grant, &tokens);
            Ok(())
        })
    }

    async fn grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<Option<Grant>, OAuthStoreError> {
        Ok(self.with(|state| {
            state
                .grants
                .iter()
                .find(|grant| {
                    &grant.authorization.client == client && &grant.authorization.account == account
                })
                .cloned()
        }))
    }

    async fn grant_of_token(&self, token: &TokenHash) -> Result<Option<Grant>, OAuthStoreError> {
        Ok(self.with(|state| {
            let access = state.access.iter().map(|(saved, grant, _)| (saved, grant));
            let refresh = state
                .refresh
                .iter()
                .map(|record| (&record.token, &record.grant));
            let (_, id) = access.chain(refresh).find(|(saved, _)| *saved == token)?;
            state.grants.iter().find(|grant| &grant.id == id).cloned()
        }))
    }

    async fn access(&self, token: &TokenHash) -> Result<Option<Access>, OAuthStoreError> {
        Ok(self.with(|state| state.access_of(token)))
    }

    async fn refresh(
        &self,
        token: &TokenHash,
        next: TokenPair,
        now: Timestamp,
    ) -> Result<Refreshed, OAuthStoreError> {
        Ok(self.with(|state| {
            let Some(record) = state
                .refresh
                .iter()
                .find(|record| &record.token == token)
                .cloned()
            else {
                return Refreshed::Unknown;
            };
            match record.replaced {
                None => {
                    if let Some(slot) = state.refresh.iter_mut().find(|slot| &slot.token == token) {
                        slot.replaced = Some((now, next.clone()));
                    }
                    state.store_pair(&record.grant, &next);
                    state
                        .access_of(&next.access)
                        .map_or(Refreshed::Unknown, Refreshed::Rotated)
                }
                Some((when, pair)) => {
                    if now.duration_since(when) <= SignedDuration::from_secs(REFRESH_GRACE_SECONDS)
                    {
                        state
                            .access_of(&pair.access)
                            .map_or(Refreshed::Unknown, Refreshed::Repeated)
                    } else {
                        Refreshed::Reused {
                            grant: record.grant,
                        }
                    }
                }
            }
        }))
    }

    async fn save_client_token(&self, client_token: ClientToken) -> Result<(), OAuthStoreError> {
        self.with(|state| state.client_tokens.push(client_token));
        Ok(())
    }

    async fn client_access(
        &self,
        token: &TokenHash,
    ) -> Result<Option<ClientAccess>, OAuthStoreError> {
        Ok(self.with(|state| {
            state
                .client_tokens
                .iter()
                .find(|saved| &saved.token == token)
                .map(|saved| saved.access.clone())
        }))
    }

    async fn revoke_client_token(&self, token: &TokenHash) -> Result<(), OAuthStoreError> {
        self.with(|state| state.client_tokens.retain(|saved| &saved.token != token));
        Ok(())
    }

    async fn create_account_token(&self, token: AccountToken) -> Result<(), OAuthStoreError> {
        self.with(|state| state.account_tokens.push(token));
        Ok(())
    }

    async fn account_tokens(
        &self,
        account: &AccountId,
    ) -> Result<Vec<AccountToken>, OAuthStoreError> {
        Ok(self.with(|state| {
            state
                .account_tokens
                .iter()
                .filter(|token| &token.account == account)
                .cloned()
                .collect()
        }))
    }

    async fn account_token(
        &self,
        token: &TokenHash,
    ) -> Result<Option<AccountToken>, OAuthStoreError> {
        Ok(self.with(|state| {
            state
                .account_tokens
                .iter()
                .find(|saved| &saved.token == token)
                .cloned()
        }))
    }

    async fn revoke_account_token(
        &self,
        account: &AccountId,
        id: &AccountTokenId,
    ) -> Result<Vec<ClientId>, OAuthStoreError> {
        self.with(|state| {
            let before = state.account_tokens.len();
            state
                .account_tokens
                .retain(|token| &token.account != account || &token.id != id);
            if state.account_tokens.len() == before {
                return Err(OAuthStoreError::AccountTokenNotFound);
            }
            let ended: Vec<Grant> = state
                .grants
                .iter()
                .filter(|grant| grant.account_token.as_ref() == Some(id))
                .cloned()
                .collect();
            for grant in &ended {
                state.drop_grant(&grant.id);
            }
            Ok(ended
                .into_iter()
                .map(|grant| grant.authorization.client)
                .collect())
        })
    }

    async fn revoke_grant(&self, grant: &GrantId) -> Result<(), OAuthStoreError> {
        self.with(|state| state.drop_grant(grant));
        Ok(())
    }

    async fn revoke_account(&self, account: &AccountId) -> Result<(), OAuthStoreError> {
        if self.with(|state| state.unreachable) {
            return Err(BackendError::new(std::io::Error::other("the store is down")).into());
        }
        self.with(|state| {
            state
                .account_tokens
                .retain(|token| &token.account != account);
            let gone: Vec<GrantId> = state
                .grants
                .iter()
                .filter(|grant| &grant.authorization.account == account)
                .map(|grant| grant.id.clone())
                .collect();
            for grant in &gone {
                state.drop_grant(grant);
            }
        });
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct FakeSubscriptions {
    items: Mutex<Vec<Subscription>>,
}

impl FakeSubscriptions {
    fn with<R>(&self, work: impl FnOnce(&mut Vec<Subscription>) -> R) -> R {
        work(&mut self.items.lock().unwrap())
    }

    pub fn all(&self) -> Vec<Subscription> {
        self.with(|items| items.clone())
    }

    pub fn put(&self, subscription: Subscription) {
        self.with(|items| items.push(subscription));
    }
}

#[async_trait]
impl SubscriptionStore for FakeSubscriptions {
    async fn create(&self, subscription: Subscription) -> Result<(), SubscriptionError> {
        self.put(subscription);
        Ok(())
    }

    async fn get(
        &self,
        client: &ClientId,
        subscription: &SubscriptionId,
    ) -> Result<Subscription, SubscriptionError> {
        self.with(|items| {
            items
                .iter()
                .find(|item| &item.client == client && &item.id == subscription)
                .cloned()
                .ok_or(SubscriptionError::NotFound)
        })
    }

    async fn list(
        &self,
        client: &ClientId,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Subscription>, SubscriptionError> {
        Ok(page(self.with(|items| {
            items
                .iter()
                .filter(|item| &item.client == client)
                .cloned()
                .collect()
        })))
    }

    async fn renew(
        &self,
        client: &ClientId,
        subscription: &SubscriptionId,
        expires_at: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.with(|items| {
            let item = items
                .iter_mut()
                .find(|item| &item.client == client && &item.id == subscription)
                .ok_or(SubscriptionError::NotFound)?;
            item.expires_at = expires_at;
            Ok(())
        })
    }

    async fn delete(
        &self,
        client: &ClientId,
        subscription: &SubscriptionId,
    ) -> Result<(), SubscriptionError> {
        self.with(|items| {
            let before = items.len();
            items.retain(|item| !(&item.client == client && &item.id == subscription));
            if items.len() == before {
                Err(SubscriptionError::NotFound)
            } else {
                Ok(())
            }
        })
    }

    async fn watchers(
        &self,
        account: &AccountId,
        targets: &[SubscriptionTarget],
        now: Timestamp,
    ) -> Result<Vec<Subscription>, SubscriptionError> {
        Ok(self.with(|items| {
            items
                .iter()
                .filter(|item| {
                    &item.account == account
                        && targets.contains(&item.target)
                        && item.expires_at > now
                })
                .cloned()
                .collect()
        }))
    }

    async fn mark_failing(
        &self,
        subscription: &SubscriptionId,
        now: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.with(|items| {
            if let Some(item) = items.iter_mut().find(|item| &item.id == subscription) {
                item.failing_since = Some(item.failing_since.map_or(now, |since| since.min(now)));
            }
        });
        Ok(())
    }

    async fn clear_failing(
        &self,
        subscription: &SubscriptionId,
        since: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.with(|items| {
            for item in items.iter_mut().filter(|item| &item.id == subscription) {
                item.failing_since = item.failing_since.filter(|found| *found != since);
            }
        });
        Ok(())
    }

    async fn end_for_grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<(), SubscriptionError> {
        self.with(|items| {
            items.retain(|item| !(&item.client == client && &item.account == account));
        });
        Ok(())
    }

    async fn end_for_client(&self, client: &ClientId) -> Result<(), SubscriptionError> {
        self.with(|items| items.retain(|item| &item.client != client));
        Ok(())
    }

    async fn end_for_account(&self, account: &AccountId) -> Result<(), SubscriptionError> {
        self.with(|items| items.retain(|item| &item.account != account));
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct FakeChangeLog {
    items: Mutex<Vec<(AccountId, Change)>>,
}

impl FakeChangeLog {
    fn with<R>(&self, work: impl FnOnce(&mut Vec<(AccountId, Change)>) -> R) -> R {
        work(&mut self.items.lock().unwrap())
    }

    pub fn all(&self) -> Vec<Change> {
        self.with(|items| items.iter().map(|(_, change)| change.clone()).collect())
    }

    pub fn put(&self, account: &AccountId, change: Change) {
        self.with(|items| items.push((account.clone(), change)));
    }
}

#[async_trait]
impl ChangeLog for FakeChangeLog {
    async fn record(&self, account: &AccountId, change: Change) -> Result<(), ChangeLogError> {
        self.put(account, change);
        Ok(())
    }

    async fn since(
        &self,
        account: &AccountId,
        resource: Resource,
        since: Timestamp,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Change>, ChangeLogError> {
        Ok(page(self.with(|items| {
            items
                .iter()
                .filter(|(owner, change)| {
                    owner == account && change.resource() == resource && change.at() >= since
                })
                .map(|(_, change)| change.clone())
                .collect()
        })))
    }

    async fn folder_before_trash(
        &self,
        account: &AccountId,
        message: &MessageId,
    ) -> Result<Option<Folder>, ChangeLogError> {
        Ok(self.with(|items| {
            items.iter().rev().find_map(|(owner, change)| match change {
                Change::Mail(ItemChange {
                    id,
                    kind:
                        LocatedKind::Updated {
                            location: Folder::Trash,
                            previous,
                        },
                    ..
                }) if owner == account && id == message && *previous != Folder::Trash => {
                    Some(*previous)
                }
                _ => None,
            })
        }))
    }

    async fn purge(&self, account: &AccountId) -> Result<(), ChangeLogError> {
        self.with(|items| items.retain(|(owner, _)| owner != account));
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct StoredMessage {
    id: MessageId,
    account: AccountId,
    raw: Bytes,
    placement: Placement,
    provider_id: Option<String>,
}

#[derive(Debug, Default)]
struct MailState {
    messages: Vec<StoredMessage>,
    deleted: Vec<(AccountId, ThreadId, DeletedMarker)>,
    sent: Vec<Bytes>,
    next: u32,
    refuse: Option<String>,
    uploads: Vec<FakeUpload>,
}

#[derive(Debug)]
struct FakeUpload {
    account: AccountId,
    id: UploadId,
    declared: NewAttachmentUpload,
    bytes: Vec<u8>,
    completed: bool,
    used_at: Timestamp,
}

impl MailState {
    fn upload(&mut self, account: &AccountId, id: &UploadId) -> Option<&mut FakeUpload> {
        self.uploads
            .iter_mut()
            .find(|found| &found.account == account && &found.id == id)
    }
}

#[derive(Debug, Default)]
pub struct FakeMail {
    state: Mutex<MailState>,
}

fn message_of(stored: &StoredMessage) -> Result<Message, MailError> {
    let parsed = parse_mail(&stored.raw).map_err(|reason| MailError::Unparsed {
        id: Some(stored.id.clone()),
        reason,
    })?;
    let thread = parsed
        .thread_key
        .as_ref()
        .map_or_else(|| stored.id.to_string(), ToString::to_string);
    Ok(Message {
        summary: MessageSummary {
            id: stored.id.clone(),
            thread: id::<ThreadId>(&thread),
            folder: stored.placement.folder,
            head: parsed.head,
            snippet: parsed.snippet,
            date: parsed
                .date
                .or(stored.placement.received_at)
                .unwrap_or(Timestamp::UNIX_EPOCH),
            read: stored.placement.read,
            starred: stored.placement.starred,
            has_attachments: !parsed.attachments.is_empty(),
        },
        body: parsed.body,
        attachments: parsed
            .attachments
            .iter()
            .enumerate()
            .map(|(index, attachment)| StoredAttachment {
                id: id(&format!("part-{index}")),
                filename: attachment.filename.clone(),
                media_type: attachment.media_type.clone(),
                content_id: attachment.content_id.clone(),
                inline: attachment.inline,
                size: u64::try_from(attachment.bytes.len()).unwrap(),
            })
            .collect(),
        received_at: stored.placement.received_at,
        delivered_to: stored.placement.delivered_to.clone(),
        message_id_header: parsed.message_id_header,
        unsubscribe: parsed.unsubscribe,
        delivery: None,
    })
}

impl FakeMail {
    fn with<R>(&self, work: impl FnOnce(&mut MailState) -> R) -> R {
        work(&mut self.state.lock().unwrap())
    }

    pub fn put(&self, account: &AccountId, raw: &[u8], folder: Folder) -> MessageId {
        self.with(|state| {
            state.next += 1;
            let message: MessageId = id(&format!("message-{}", state.next));
            state.messages.push(StoredMessage {
                id: message.clone(),
                account: account.clone(),
                raw: Bytes::copy_from_slice(raw),
                placement: Placement {
                    folder,
                    read: false,
                    starred: false,
                    received_at: None,
                    delivered_to: Vec::new(),
                },
                provider_id: None,
            });
            message
        })
    }

    pub fn folder_of(&self, message: &MessageId) -> Option<Folder> {
        self.with(|state| {
            state
                .messages
                .iter()
                .find(|stored| &stored.id == message)
                .map(|stored| stored.placement.folder)
        })
    }

    pub fn sent(&self) -> Vec<Bytes> {
        self.with(|state| state.sent.clone())
    }

    pub fn count(&self, account: &AccountId) -> usize {
        self.with(|state| {
            state
                .messages
                .iter()
                .filter(|stored| &stored.account == account)
                .count()
        })
    }

    pub fn refuse_sending(&self, reason: &str) {
        self.with(|state| state.refuse = Some(reason.to_owned()));
    }

    fn mine(&self, account: &AccountId, folder: Option<Folder>) -> Vec<StoredMessage> {
        self.with(|state| {
            state
                .messages
                .iter()
                .filter(|stored| {
                    &stored.account == account
                        && folder.is_none_or(|folder| stored.placement.folder == folder)
                })
                .cloned()
                .collect()
        })
    }

    fn one(&self, account: &AccountId, message: &MessageId) -> Result<StoredMessage, MailError> {
        self.mine(account, None)
            .into_iter()
            .find(|stored| &stored.id == message)
            .ok_or(MailError::NotFound)
    }
}

#[async_trait]
impl Mail for FakeMail {
    fn largest_message(&self) -> u64 {
        LARGEST_MESSAGE
    }

    async fn list(
        &self,
        account: &AccountId,
        folder: Folder,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError> {
        self.mine(account, Some(folder))
            .iter()
            .map(|stored| message_of(stored).map(|message| message.summary))
            .collect::<Result<_, _>>()
            .map(page)
    }

    async fn ids(
        &self,
        account: &AccountId,
        folder: Folder,
        _cursor: Option<Cursor>,
    ) -> Result<Page<MessageId>, MailError> {
        Ok(page(
            self.mine(account, Some(folder))
                .into_iter()
                .map(|stored| stored.id)
                .collect(),
        ))
    }

    async fn lookup(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageSummary>, MailError> {
        self.mine(account, None)
            .iter()
            .filter(|stored| ids.as_slice().contains(&stored.id))
            .map(|stored| message_of(stored).map(|message| message.summary))
            .collect()
    }

    async fn unread(&self, account: &AccountId, folder: Folder) -> Result<u64, MailError> {
        let unread = self
            .mine(account, Some(folder))
            .iter()
            .filter(|stored| !stored.placement.read)
            .count();
        Ok(u64::try_from(unread).unwrap())
    }

    async fn get(&self, account: &AccountId, message: &MessageId) -> Result<Message, MailError> {
        message_of(&self.one(account, message)?)
    }

    async fn threads(
        &self,
        _account: &AccountId,
        _folder: Folder,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<ThreadSummary>, MailError> {
        Ok(page(Vec::new()))
    }

    async fn thread(&self, account: &AccountId, thread: &ThreadId) -> Result<Thread, MailError> {
        Ok(Thread {
            messages: self
                .mine(account, None)
                .iter()
                .filter_map(|stored| message_of(stored).ok())
                .filter(|message| &message.summary.thread == thread)
                .collect(),
            deleted: self.with(|state| {
                state
                    .deleted
                    .iter()
                    .filter(|(owner, of, _)| owner == account && of == thread)
                    .map(|(_, _, marker)| *marker)
                    .collect()
            }),
        })
    }

    async fn search(
        &self,
        account: &AccountId,
        _query: SearchQuery<MailTerm>,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError> {
        Ok(page(
            self.mine(account, None)
                .iter()
                .filter_map(|stored| message_of(stored).ok().map(|message| message.summary))
                .collect(),
        ))
    }

    async fn find_received(
        &self,
        account: &AccountId,
        header: &metis_gateway_contract::mail::MessageIdHeader,
    ) -> Result<Option<MessageId>, MailError> {
        Ok(self.mine(account, None).into_iter().find_map(|stored| {
            stored.placement.received_at?;
            let parsed = parse_mail(&stored.raw).ok()?;
            (parsed.message_id_header.as_ref() == Some(header)).then_some(stored.id)
        }))
    }

    async fn find_by_provider_id(
        &self,
        account: &AccountId,
        provider_id: &str,
    ) -> Result<Option<MessageId>, MailError> {
        Ok(self
            .mine(account, None)
            .into_iter()
            .find(|stored| stored.provider_id.as_deref() == Some(provider_id))
            .map(|stored| stored.id))
    }

    async fn headers(
        &self,
        account: &AccountId,
        message: &MessageId,
        names: &[HeaderName],
    ) -> Result<Vec<MessageHeader>, MailError> {
        let stored = self.one(account, message)?;
        let parsed = parse_mail(&stored.raw).map_err(|reason| MailError::Unparsed {
            id: Some(stored.id),
            reason,
        })?;
        Ok(parsed
            .header_block
            .headers
            .into_iter()
            .filter(|header| names.contains(&header.name))
            .collect())
    }

    async fn send(
        &self,
        account: &AccountId,
        raw: Bytes,
        copy: Placement,
        draft: Option<&MessageId>,
    ) -> Result<Sent, MailError> {
        if let Some(reason) = self.with(|state| state.refuse.clone()) {
            return Err(MailError::Rejected(reason));
        }
        let parsed = parse_mail(&raw).map_err(|reason| MailError::Unparsed { id: None, reason })?;
        let header = parsed.message_id_header.ok_or(MailError::Rejected(
            "a message needs a Message-ID".to_owned(),
        ))?;
        self.with(|state| state.sent.push(raw.clone()));
        let copy_id = if let Some(draft) = draft {
            self.replace(account, draft, raw, copy).await?;
            draft.clone()
        } else {
            self.store(account, raw, copy, None).await?
        };
        Ok(Sent {
            message_id_header: header,
            id: Some(copy_id),
        })
    }

    async fn store(
        &self,
        account: &AccountId,
        raw: Bytes,
        placement: Placement,
        provider_id: Option<&str>,
    ) -> Result<MessageId, MailError> {
        parse_mail(&raw).map_err(|reason| MailError::Unparsed { id: None, reason })?;
        let message = self.put(account, &raw, placement.folder);
        self.with(|state| {
            if let Some(stored) = state
                .messages
                .iter_mut()
                .find(|stored| stored.id == message)
            {
                stored.placement = placement;
                stored.provider_id = provider_id.map(str::to_owned);
            }
        });
        Ok(message)
    }

    async fn replace(
        &self,
        account: &AccountId,
        message: &MessageId,
        raw: Bytes,
        placement: Placement,
    ) -> Result<(), MailError> {
        self.with(|state| {
            let stored = state
                .messages
                .iter_mut()
                .find(|stored| &stored.account == account && &stored.id == message)
                .ok_or(MailError::NotFound)?;
            stored.raw = raw;
            stored.placement = placement;
            Ok(())
        })
    }

    async fn set_flags(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        flags: Flags,
    ) -> Result<(), MailError> {
        self.with(|state| {
            for stored in state
                .messages
                .iter_mut()
                .filter(|stored| &stored.account == account && ids.as_slice().contains(&stored.id))
            {
                if let Some(read) = flags.read {
                    stored.placement.read = read;
                }
                if let Some(starred) = flags.starred {
                    stored.placement.starred = starred;
                }
            }
        });
        Ok(())
    }

    async fn folders(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError> {
        Ok(self
            .mine(account, None)
            .into_iter()
            .filter(|stored| ids.as_slice().contains(&stored.id))
            .map(|stored| MessageFolder {
                id: stored.id,
                folder: stored.placement.folder,
            })
            .collect())
    }

    async fn move_to(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        folder: Folder,
    ) -> Result<Vec<MessageFolder>, MailError> {
        Ok(self.with(|state| {
            state
                .messages
                .iter_mut()
                .filter(|stored| &stored.account == account && ids.as_slice().contains(&stored.id))
                .map(|stored| {
                    let previous = stored.placement.folder;
                    stored.placement.folder = folder;
                    MessageFolder {
                        id: stored.id.clone(),
                        folder: previous,
                    }
                })
                .collect()
        }))
    }

    async fn empty_trash(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<Vec<MessageFolder>, MailError> {
        Ok(self.with(|state| {
            let (gone, kept) = std::mem::take(&mut state.messages)
                .into_iter()
                .partition::<Vec<_>, _>(|stored| {
                    let placement = &stored.placement;
                    &stored.account == account
                        && matches!(placement.folder, Folder::Trash | Folder::Spam)
                        && placement.received_at.is_some_and(|at| at < before)
                });
            state.messages = kept;
            gone.into_iter()
                .map(|stored| MessageFolder {
                    id: stored.id,
                    folder: stored.placement.folder,
                })
                .collect()
        }))
    }

    async fn delete(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError> {
        Ok(self.with(|state| {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.messages)
                .into_iter()
                .partition(|stored| {
                    &stored.account == account && ids.as_slice().contains(&stored.id)
                });
            state.messages = kept;
            for message in gone.iter().filter_map(|stored| message_of(stored).ok()) {
                state.deleted.push((
                    account.clone(),
                    message.summary.thread,
                    DeletedMarker {
                        date: message.summary.date,
                        deleted_at: at("2026-03-04T12:00:00Z"),
                    },
                ));
            }
            gone.into_iter()
                .map(|stored| MessageFolder {
                    id: stored.id,
                    folder: stored.placement.folder,
                })
                .collect()
        }))
    }

    async fn raw(&self, account: &AccountId, message: &MessageId) -> Result<Blob, MailError> {
        let stored = self.one(account, message)?;
        Ok(Blob {
            media_type: id("message/rfc822"),
            size: Some(u64::try_from(stored.raw.len()).unwrap()),
            body: body_of(stored.raw),
        })
    }

    async fn attachment(
        &self,
        account: &AccountId,
        message: &MessageId,
        attachment: &AttachmentId,
    ) -> Result<Blob, MailError> {
        let stored = self.one(account, message)?;
        let parsed = parse_mail(&stored.raw).map_err(|reason| MailError::Unparsed {
            id: Some(stored.id),
            reason,
        })?;
        let index: usize = attachment
            .as_str()
            .strip_prefix("part-")
            .and_then(|index| index.parse().ok())
            .ok_or(MailError::AttachmentNotFound)?;
        let found = parsed
            .attachments
            .get(index)
            .ok_or(MailError::AttachmentNotFound)?;
        Ok(Blob {
            media_type: found.media_type.clone(),
            size: Some(u64::try_from(found.bytes.len()).unwrap()),
            body: body_of(found.bytes.clone()),
        })
    }

    async fn add_delivered_to(
        &self,
        account: &AccountId,
        message: &MessageId,
        address: &EmailAddress,
    ) -> Result<(), MailError> {
        self.with(|state| {
            let known = state
                .messages
                .iter_mut()
                .find(|stored| &stored.account == account && &stored.id == message)
                .map(|stored| &mut stored.placement.delivered_to);
            if let Some(known) = known
                && !known.iter().any(|known| known.is_same_mailbox(address))
            {
                known.push(address.clone());
            }
        });
        Ok(())
    }

    async fn record_delivery(
        &self,
        account: &AccountId,
        provider_id: &str,
        _delivery: metis_gateway_contract::mail::Delivery,
    ) -> Result<Option<MessageId>, MailError> {
        self.find_by_provider_id(account, provider_id).await
    }

    async fn assign_message_id(
        &self,
        _: &AccountId,
        _: &MessageId,
        _: &metis_gateway_contract::mail::MessageIdHeader,
    ) -> Result<(), MailError> {
        Ok(())
    }

    async fn start_upload(
        &self,
        account: &AccountId,
        declared: NewAttachmentUpload,
    ) -> Result<Upload, MailError> {
        if declared.size > LARGEST_ATTACHMENT {
            return Err(MailError::AttachmentTooLarge);
        }
        self.with(|state| {
            let upload: UploadId = id(&format!("upload-{}", state.uploads.len() + 1));
            let part_size = declared.size;
            state.uploads.push(FakeUpload {
                account: account.clone(),
                id: upload.clone(),
                declared,
                bytes: Vec::new(),
                completed: false,
                used_at: at("2026-03-04T12:00:00Z"),
            });
            Ok(Upload {
                id: upload,
                part_size,
                target: UploadTarget::Relay { part_count: 1 },
            })
        })
    }

    async fn write_part(
        &self,
        account: &AccountId,
        upload: &UploadId,
        _number: u32,
        mut body: Body,
    ) -> Result<(), MailError> {
        let mut written = Vec::new();
        while let Some(chunk) = body.next().await {
            written.extend_from_slice(&chunk.map_err(BackendError::new)?);
        }
        self.with(|state| {
            let found = state
                .upload(account, upload)
                .filter(|found| !found.completed)
                .ok_or(MailError::UploadNotFound)?;
            found.bytes = written;
            Ok(())
        })
    }

    async fn complete_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<(), MailError> {
        self.with(|state| {
            let found = state
                .upload(account, upload)
                .ok_or(MailError::UploadNotFound)?;
            if u64::try_from(found.bytes.len()).unwrap() != found.declared.size {
                return Err(MailError::UploadIncomplete);
            }
            found.completed = true;
            Ok(())
        })
    }

    async fn uploaded(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<UploadedAttachment, MailError> {
        self.with(|state| {
            let found = state
                .upload(account, upload)
                .ok_or(MailError::UploadNotFound)?;
            if !found.completed {
                return Err(MailError::UploadIncomplete);
            }
            Ok(UploadedAttachment {
                filename: found.declared.filename.clone(),
                blob: Blob {
                    media_type: found.declared.media_type.clone(),
                    size: Some(found.declared.size),
                    body: body_of(Bytes::from(found.bytes.clone())),
                },
            })
        })
    }

    async fn delete_upload(&self, account: &AccountId, upload: &UploadId) -> Result<(), MailError> {
        self.with(|state| {
            state
                .upload(account, upload)
                .ok_or(MailError::UploadNotFound)?;
            state
                .uploads
                .retain(|found| &found.account != account || &found.id != upload);
            Ok(())
        })
    }

    async fn delete_uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<(), MailError> {
        self.with(|state| {
            state
                .uploads
                .retain(|found| &found.account != account || found.used_at >= before);
        });
        Ok(())
    }

    async fn used(&self, account: &AccountId) -> Result<u64, MailError> {
        Ok(self
            .mine(account, None)
            .iter()
            .map(|stored| u64::try_from(stored.raw.len()).unwrap())
            .sum())
    }

    async fn purge(&self, account: &AccountId) -> Result<(), MailError> {
        self.with(|state| state.messages.retain(|stored| &stored.account != account));
        Ok(())
    }
}

#[derive(Debug)]
struct FakeSlugger;

impl Slugger for FakeSlugger {
    fn slug(&self, name: &ShortName) -> Result<Slug, SlugError> {
        name.as_str().to_lowercase().replace(' ', "-").try_into()
    }
}

#[derive(Debug, Default)]
struct CalendarState {
    events: Vec<(AccountId, Event)>,
    groups: Vec<(AccountId, EventGroup)>,
    links: Vec<(AccountId, CalendarLink)>,
    unmatched: Vec<EventId>,
    next: u32,
}

#[derive(Debug, Default)]
pub struct FakeCalendar {
    state: Mutex<CalendarState>,
}

fn apply<T>(slot: &mut Option<T>, edit: Edit<T>) {
    match edit {
        Edit::Keep => {}
        Edit::Clear => *slot = None,
        Edit::Set(value) => *slot = Some(value),
    }
}

impl FakeCalendar {
    fn with<R>(&self, work: impl FnOnce(&mut CalendarState) -> R) -> R {
        work(&mut self.state.lock().unwrap())
    }

    pub fn all(&self) -> Vec<Event> {
        self.with(|state| {
            state
                .events
                .iter()
                .map(|(_, event)| event.clone())
                .collect()
        })
    }

    pub fn unmatch(&self, event: &EventId) {
        self.with(|state| state.unmatched.push(event.clone()));
    }

    fn mine(&self, account: &AccountId) -> Vec<Event> {
        self.with(|state| {
            state
                .events
                .iter()
                .filter(|(owner, _)| owner == account)
                .map(|(_, event)| event.clone())
                .collect()
        })
    }
}

#[async_trait]
impl Calendar for FakeCalendar {
    async fn list(
        &self,
        account: &AccountId,
        _from: Timestamp,
        _to: Timestamp,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        Ok(page(self.mine(account)))
    }

    async fn every(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        let mut found = self.mine(account);
        found.retain(|event| group.is_none_or(|slug| &event.details.group == slug));
        Ok(page(found))
    }

    async fn get(&self, account: &AccountId, event: &EventId) -> Result<Event, CalendarError> {
        self.mine(account)
            .into_iter()
            .find(|found| &found.id == event)
            .ok_or(CalendarError::NotFound)
    }

    async fn override_of(
        &self,
        account: &AccountId,
        series: &EventId,
        original_start: &EventTime,
    ) -> Result<Option<Event>, CalendarError> {
        Ok(self.mine(account).into_iter().find(|event| {
            event.details.series.as_ref().is_some_and(|reference| {
                &reference.series == series && &reference.original_start == original_start
            })
        }))
    }

    async fn overrides(
        &self,
        account: &AccountId,
        series: &[EventId],
    ) -> Result<Vec<SeriesRef>, CalendarError> {
        Ok(self
            .mine(account)
            .into_iter()
            .filter_map(|event| event.details.series)
            .filter(|reference| series.contains(&reference.series))
            .collect())
    }

    async fn with_uid(
        &self,
        account: &AccountId,
        uid: &EventUid,
    ) -> Result<Vec<Event>, CalendarError> {
        let mut found = self.mine(account);
        found.retain(|event| &event.scheduling.uid == uid);
        Ok(found)
    }

    async fn replace(
        &self,
        account: &AccountId,
        event: &EventId,
        draft: EventDraft,
    ) -> Result<(), CalendarError> {
        self.with(|state| {
            let (_, found) = state
                .events
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == event)
                .ok_or(CalendarError::NotFound)?;
            *found = Event::new(found.id.clone(), draft, found.created_at, found.updated_at);
            Ok(())
        })
    }

    async fn create(&self, account: &AccountId, draft: EventDraft) -> Result<Event, CalendarError> {
        Ok(self.with(|state| {
            state.next += 1;
            let made = at("2026-03-01T08:00:00Z");
            let event = Event::new(id(&format!("event-{}", state.next)), draft, made, made);
            state.events.push((account.clone(), event.clone()));
            event
        }))
    }

    async fn update(
        &self,
        account: &AccountId,
        event: &EventId,
        patch: EventPatch,
    ) -> Result<Event, CalendarError> {
        self.with(|state| {
            let (_, found) = state
                .events
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == event)
                .ok_or(CalendarError::NotFound)?;
            let mut draft = found.draft();
            draft.apply(patch);
            *found = Event::new(found.id.clone(), draft, found.created_at, found.updated_at);
            Ok(found.clone())
        })
    }

    async fn delete(&self, account: &AccountId, event: &EventId) -> Result<(), CalendarError> {
        self.with(|state| {
            let before = state.events.len();
            state
                .events
                .retain(|(owner, found)| !(owner == account && &found.id == event));
            if state.events.len() == before {
                Err(CalendarError::NotFound)
            } else {
                Ok(())
            }
        })
    }

    async fn respond(
        &self,
        account: &AccountId,
        event: &EventId,
        attendee: &EmailAddress,
        reply: Reply,
        at: Timestamp,
    ) -> Result<(), CalendarError> {
        self.with(|state| {
            let (_, found) = state
                .events
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == event)
                .ok_or(CalendarError::NotFound)?;
            let invited = found
                .attendees
                .iter_mut()
                .find(|candidate| candidate.invitee.email.is_same_mailbox(attendee))
                .ok_or(CalendarError::NotInvited)?;
            invited.response = reply.into();
            invited.response_at = Some(at);
            Ok(())
        })
    }

    async fn search(
        &self,
        account: &AccountId,
        _query: SearchQuery<CalendarTerm>,
        _from: Timestamp,
        _to: Timestamp,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        let unmatched = self.with(|state| state.unmatched.clone());
        Ok(page(
            self.mine(account)
                .into_iter()
                .filter(|event| !unmatched.contains(&event.id))
                .collect(),
        ))
    }

    async fn groups(&self, account: &AccountId) -> Result<Vec<EventGroup>, CalendarError> {
        let primary = EventGroup {
            slug: id(PRIMARY_GROUP),
            name: id("Primary"),
            color: None,
        };
        Ok(self.with(|state| {
            let others = state
                .groups
                .iter()
                .filter(|(owner, _)| owner == account)
                .map(|(_, group)| group.clone());
            std::iter::once(primary).chain(others).collect()
        }))
    }

    async fn create_group(
        &self,
        account: &AccountId,
        group: EventGroup,
    ) -> Result<(), CalendarError> {
        self.with(|state| {
            let known = state
                .groups
                .iter()
                .any(|(owner, known)| owner == account && known.slug == group.slug);
            if known || EventGroup::is_primary(&group.slug) {
                return Err(CalendarError::GroupTaken);
            }
            state.groups.push((account.clone(), group));
            Ok(())
        })
    }

    async fn update_group(
        &self,
        account: &AccountId,
        slug: &Slug,
        name: Option<ShortName>,
        color: Edit<Color>,
    ) -> Result<EventGroup, CalendarError> {
        self.with(|state| {
            let (_, group) = state
                .groups
                .iter_mut()
                .find(|(owner, group)| owner == account && &group.slug == slug)
                .ok_or(CalendarError::GroupNotFound)?;
            if let Some(name) = name {
                group.name = name;
            }
            apply(&mut group.color, color);
            Ok(group.clone())
        })
    }

    async fn delete_group(
        &self,
        account: &AccountId,
        slug: &Slug,
    ) -> Result<Vec<EventId>, CalendarError> {
        if EventGroup::is_primary(slug) {
            return Err(CalendarError::PrimaryGroup);
        }
        self.with(|state| {
            let index = state
                .groups
                .iter()
                .position(|(owner, group)| owner == account && &group.slug == slug)
                .ok_or(CalendarError::GroupNotFound)?;
            state.groups.remove(index);
            let mut moved = Vec::new();
            for (owner, event) in &mut state.events {
                if owner == account && &event.details.group == slug {
                    event.details.group = id(PRIMARY_GROUP);
                    moved.push(event.id.clone());
                }
            }
            Ok(moved)
        })
    }

    async fn links(&self, account: &AccountId) -> Result<Vec<CalendarLink>, CalendarError> {
        Ok(self.with(|state| {
            let mine = state.links.iter().filter(|(owner, _)| owner == account);
            mine.map(|(_, link)| link.clone()).collect()
        }))
    }

    async fn linked(
        &self,
        secret: &LinkSecret,
    ) -> Result<Option<(AccountId, Option<Slug>)>, CalendarError> {
        Ok(self.with(|state| {
            let found = state.links.iter().find(|(_, link)| &link.secret == secret);
            found.map(|(owner, link)| (owner.clone(), link.group.clone()))
        }))
    }

    async fn create_link(
        &self,
        account: &AccountId,
        link: CalendarLink,
    ) -> Result<(), CalendarError> {
        let groups = self.groups(account).await?;
        if let Some(slug) = &link.group
            && !groups.iter().any(|group| &group.slug == slug)
        {
            return Err(CalendarError::GroupNotFound);
        }
        self.with(|state| {
            let known = |(owner, known): &(AccountId, CalendarLink)| {
                owner == account && known.group == link.group
            };
            if state.links.iter().any(known) {
                return Err(CalendarError::LinkExists);
            }
            state.links.push((account.clone(), link));
            Ok(())
        })
    }

    async fn reset_link(
        &self,
        account: &AccountId,
        link: CalendarLink,
    ) -> Result<(), CalendarError> {
        self.with(|state| {
            let (_, found) = state
                .links
                .iter_mut()
                .find(|(owner, known)| owner == account && known.group == link.group)
                .ok_or(CalendarError::NoLink)?;
            *found = link;
            Ok(())
        })
    }

    async fn delete_link(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
    ) -> Result<(), CalendarError> {
        self.with(|state| {
            let before = state.links.len();
            state
                .links
                .retain(|(owner, link)| owner != account || link.group.as_ref() != group);
            if state.links.len() == before {
                Err(CalendarError::NoLink)
            } else {
                Ok(())
            }
        })
    }

    async fn purge(&self, account: &AccountId) -> Result<(), CalendarError> {
        self.with(|state| state.events.retain(|(owner, _)| owner != account));
        Ok(())
    }
}

#[derive(Debug, Default)]
struct ContactsState {
    contacts: Vec<(AccountId, Contact)>,
    groups: Vec<(AccountId, Group)>,
    next: u32,
}

#[derive(Debug, Default)]
pub struct FakeContacts {
    state: Mutex<ContactsState>,
}

impl FakeContacts {
    fn with<R>(&self, work: impl FnOnce(&mut ContactsState) -> R) -> R {
        work(&mut self.state.lock().unwrap())
    }
}

#[async_trait]
impl Contacts for FakeContacts {
    async fn list(
        &self,
        account: &AccountId,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Contact>, ContactsError> {
        Ok(page(self.with(|state| {
            state
                .contacts
                .iter()
                .filter(|(owner, _)| owner == account)
                .map(|(_, contact)| contact.clone())
                .collect()
        })))
    }

    async fn get(
        &self,
        account: &AccountId,
        contact: &ContactId,
    ) -> Result<Contact, ContactsError> {
        self.with(|state| {
            state
                .contacts
                .iter()
                .find(|(owner, found)| owner == account && &found.id == contact)
                .map(|(_, found)| found.clone())
                .ok_or(ContactsError::NotFound)
        })
    }

    async fn create(
        &self,
        account: &AccountId,
        card: ContactCard,
    ) -> Result<Contact, ContactsError> {
        Ok(self.with(|state| {
            state.next += 1;
            let contact = Contact {
                id: id(&format!("contact-{}", state.next)),
                etag: id(&format!("rev-{}", state.next)),
                card,
                updated_at: at("2026-03-02T09:00:00Z"),
            };
            state.contacts.push((account.clone(), contact.clone()));
            contact
        }))
    }

    async fn replace(
        &self,
        account: &AccountId,
        contact: &ContactId,
        card: ContactCard,
        if_match: &ETag,
    ) -> Result<Contact, ContactsError> {
        self.with(|state| {
            state.next += 1;
            let next = state.next;
            let (_, found) = state
                .contacts
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == contact)
                .ok_or(ContactsError::NotFound)?;
            if &found.etag != if_match {
                return Err(ContactsError::EtagMismatch);
            }
            found.card = card;
            found.etag = id(&format!("rev-{next}"));
            Ok(found.clone())
        })
    }

    async fn delete(
        &self,
        account: &AccountId,
        contact: &ContactId,
        if_match: &ETag,
    ) -> Result<(), ContactsError> {
        self.with(|state| {
            let index = state
                .contacts
                .iter()
                .position(|(owner, found)| owner == account && &found.id == contact)
                .ok_or(ContactsError::NotFound)?;
            if state
                .contacts
                .get(index)
                .is_some_and(|(_, found)| &found.etag != if_match)
            {
                return Err(ContactsError::EtagMismatch);
            }
            state.contacts.remove(index);
            Ok(())
        })
    }

    async fn lookup(
        &self,
        account: &AccountId,
        emails: &LookupEmails,
    ) -> Result<Vec<Contact>, ContactsError> {
        Ok(self.with(|state| {
            state
                .contacts
                .iter()
                .filter(|(owner, found)| {
                    owner == account
                        && found
                            .card
                            .emails
                            .iter()
                            .any(|email| emails.as_slice().contains(&email.address))
                })
                .map(|(_, found)| found.clone())
                .collect()
        }))
    }

    async fn groups(&self, account: &AccountId) -> Result<Vec<Group>, ContactsError> {
        Ok(self.with(|state| {
            state
                .groups
                .iter()
                .filter(|(owner, _)| owner == account)
                .map(|(_, group)| group.clone())
                .collect()
        }))
    }

    async fn create_group(
        &self,
        account: &AccountId,
        name: ShortName,
    ) -> Result<Group, ContactsError> {
        self.with(|state| {
            if state
                .groups
                .iter()
                .any(|(owner, group)| owner == account && group.name == name)
            {
                return Err(ContactsError::GroupNameTaken);
            }
            state.next += 1;
            let group = Group {
                id: id(&format!("group-{}", state.next)),
                name,
            };
            state.groups.push((account.clone(), group.clone()));
            Ok(group)
        })
    }

    async fn rename_group(
        &self,
        account: &AccountId,
        wanted: &GroupId,
        name: ShortName,
    ) -> Result<Group, ContactsError> {
        self.with(|state| {
            let (_, group) = state
                .groups
                .iter_mut()
                .find(|(owner, group)| owner == account && &group.id == wanted)
                .ok_or(ContactsError::GroupNotFound)?;
            group.name = name;
            Ok(group.clone())
        })
    }

    async fn delete_group(
        &self,
        account: &AccountId,
        wanted: &GroupId,
    ) -> Result<Vec<ContactId>, ContactsError> {
        self.with(|state| {
            let index = state
                .groups
                .iter()
                .position(|(owner, group)| owner == account && &group.id == wanted)
                .ok_or(ContactsError::GroupNotFound)?;
            state.groups.remove(index);
            let mut left = Vec::new();
            for (owner, contact) in &mut state.contacts {
                if owner == account && contact.card.groups.contains(wanted) {
                    contact.card.groups.retain(|group| group != wanted);
                    left.push(contact.id.clone());
                }
            }
            Ok(left)
        })
    }

    async fn search(
        &self,
        account: &AccountId,
        _query: SearchQuery<ContactTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError> {
        self.list(account, cursor, limit).await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), ContactsError> {
        self.with(|state| state.contacts.retain(|(owner, _)| owner != account));
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct FakeDrive {
    entries: Mutex<Vec<(AccountId, Entry)>>,
    uploads: Mutex<Vec<(AccountId, UploadId, Timestamp)>>,
}

impl FakeDrive {
    fn uploads<R>(&self, work: impl FnOnce(&mut Vec<(AccountId, UploadId, Timestamp)>) -> R) -> R {
        work(&mut self.uploads.lock().unwrap())
    }

    pub fn begin(&self, account: &AccountId, upload: &str, at: Timestamp) {
        self.uploads(|uploads| uploads.push((account.clone(), id(upload), at)));
    }

    pub fn unfinished(&self) -> Vec<String> {
        self.uploads(|uploads| uploads.iter().map(|(_, id, _)| id.to_string()).collect())
    }

    fn with<R>(&self, work: impl FnOnce(&mut Vec<(AccountId, Entry)>) -> R) -> R {
        work(&mut self.entries.lock().unwrap())
    }
}

#[async_trait]
impl Drive for FakeDrive {
    fn transfer(&self) -> Transfer {
        Transfer::Relay
    }

    async fn list(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        Ok(page(self.with(|entries| {
            entries
                .iter()
                .filter(|(owner, entry)| {
                    owner == account
                        && entry.parent.as_ref() == parent
                        && entry.trashed_at.is_none()
                })
                .map(|(_, entry)| entry.clone())
                .collect()
        })))
    }

    async fn get(&self, account: &AccountId, entry: &EntryId) -> Result<Entry, DriveError> {
        self.with(|entries| {
            entries
                .iter()
                .find(|(owner, found)| owner == account && &found.id == entry)
                .map(|(_, found)| found.clone())
                .ok_or(DriveError::NotFound)
        })
    }

    async fn quota(&self, _account: &AccountId) -> Result<Quota, DriveError> {
        Ok(Quota {
            used: 4096,
            total: Some(1_048_576),
        })
    }

    async fn search(
        &self,
        account: &AccountId,
        _query: SearchQuery<DriveTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        self.list(account, None, cursor, limit).await
    }

    async fn create_folder(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        name: EntryName,
    ) -> Result<Entry, DriveError> {
        Ok(self.with(|entries| {
            let entry = Entry {
                id: id(&format!("entry-{}", entries.len() + 1)),
                name,
                kind: EntryKind::Folder,
                parent: parent.cloned(),
                size: None,
                media_type: None,
                created_at: at("2026-03-03T10:00:00Z"),
                modified_at: at("2026-03-03T10:00:00Z"),
                trashed_at: None,
                trashed_from: None,
            };
            entries.push((account.clone(), entry.clone()));
            entry
        }))
    }

    async fn update(
        &self,
        account: &AccountId,
        entry: &EntryId,
        update: EntryUpdate,
    ) -> Result<UpdatedEntry, DriveError> {
        self.with(|entries| {
            let (_, found) = entries
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == entry)
                .ok_or(DriveError::NotFound)?;
            let previous_parent = found.parent.clone();
            if let Some(name) = update.name {
                found.name = name;
            }
            apply(&mut found.parent, update.parent);
            Ok(UpdatedEntry {
                entry: found.clone(),
                previous_parent,
            })
        })
    }

    async fn copy(
        &self,
        _account: &AccountId,
        _entry: &EntryId,
        _parent: Option<&EntryId>,
        _name: Option<EntryName>,
    ) -> Result<Entry, DriveError> {
        Err(DriveError::NotFound)
    }

    async fn delete(&self, account: &AccountId, entry: &EntryId) -> Result<Entry, DriveError> {
        self.with(|entries| {
            let index = entries
                .iter()
                .position(|(owner, found)| owner == account && &found.id == entry)
                .ok_or(DriveError::NotFound)?;
            let (_, gone) = entries.remove(index);
            Ok(gone)
        })
    }

    async fn trashed(
        &self,
        account: &AccountId,
        _cursor: Option<Cursor>,
        _limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        Ok(page(self.with(|entries| {
            entries
                .iter()
                .filter(|(owner, entry)| owner == account && entry.trashed_at.is_some())
                .map(|(_, entry)| entry.clone())
                .collect()
        })))
    }

    async fn trash(&self, account: &AccountId, entry: &EntryId) -> Result<Entry, DriveError> {
        self.with(|entries| {
            let (_, found) = entries
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == entry)
                .ok_or(DriveError::NotFound)?;
            found.trashed_from = found.parent.take();
            found.trashed_at = Some(at("2026-03-04T12:00:00Z"));
            Ok(found.clone())
        })
    }

    async fn restore(
        &self,
        account: &AccountId,
        entry: &EntryId,
        place: EntryUpdate,
    ) -> Result<RestoredEntry, DriveError> {
        let folder = self.create_folder(account, None, id("Kiln")).await?;
        self.with(|entries| {
            let (_, found) = entries
                .iter_mut()
                .find(|(owner, found)| owner == account && &found.id == entry)
                .ok_or(DriveError::NotFound)?;
            found.trashed_at = None;
            found.trashed_from = None;
            found.parent = Some(folder.id.clone());
            if let Some(name) = place.name {
                found.name = name;
            }
            apply(&mut found.parent, place.parent);
            Ok(RestoredEntry {
                entry: found.clone(),
                folders: vec![folder],
            })
        })
    }

    async fn empty_trash(
        &self,
        account: &AccountId,
        before: Option<Timestamp>,
    ) -> Result<(), DriveError> {
        self.with(|entries| {
            entries.retain(|(owner, entry)| {
                let old = |at| before.is_none_or(|before| at < before);
                owner != account || !entry.trashed_at.is_some_and(old)
            });
        });
        Ok(())
    }

    async fn download(
        &self,
        _account: &AccountId,
        _entry: &EntryId,
    ) -> Result<DownloadTarget, DriveError> {
        Ok(DownloadTarget::Relay)
    }

    async fn read(&self, _account: &AccountId, _entry: &EntryId) -> Result<Blob, DriveError> {
        Err(DriveError::NotFound)
    }

    async fn start_upload(
        &self,
        _account: &AccountId,
        _upload: NewUpload,
    ) -> Result<Upload, DriveError> {
        Err(DriveError::QuotaExceeded)
    }

    async fn write_part(
        &self,
        _account: &AccountId,
        _upload: &UploadId,
        _number: u32,
        mut body: Body,
    ) -> Result<(), DriveError> {
        while body.next().await.is_some() {}
        Err(DriveError::UploadNotFound)
    }

    async fn complete_upload(
        &self,
        _account: &AccountId,
        _upload: &UploadId,
    ) -> Result<Entry, DriveError> {
        Err(DriveError::UploadNotFound)
    }

    async fn cancel_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<(), DriveError> {
        self.uploads(|uploads| {
            let index = uploads
                .iter()
                .position(|(owner, found, _)| owner == account && found == upload)
                .ok_or(DriveError::UploadNotFound)?;
            uploads.remove(index);
            Ok(())
        })
    }

    async fn cancel_uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<(), DriveError> {
        self.uploads(|uploads| {
            uploads.retain(|(owner, _, at)| owner != account || *at >= before);
        });
        Ok(())
    }

    async fn purge(&self, account: &AccountId) -> Result<(), DriveError> {
        self.with(|entries| entries.retain(|(owner, _)| owner != account));
        Ok(())
    }
}

#[derive(Debug)]
pub struct Fakes {
    pub platform: Arc<FakePlatform>,
    pub accounts: Arc<FakeAccounts>,
    pub oauth: Arc<FakeOAuth>,
    pub subscriptions: Arc<FakeSubscriptions>,
    pub changes: Arc<FakeChangeLog>,
    pub mail: Arc<FakeMail>,
    pub calendar: Arc<FakeCalendar>,
    pub contacts: Arc<FakeContacts>,
    pub drive: Arc<FakeDrive>,
}

pub fn settings() -> Settings {
    Settings {
        domain: id::<Domain>(DOMAIN),
        public_url: id(PUBLIC_URL),
        admin_key: token::hash(ADMIN_KEY),
        token_key: TokenKey::new([7; 32]),
        signing_keys: SigningKeys::new(vec![SEED]).unwrap(),
        max_body_bytes: 65_536,
        empty_trash_days: EmptyTrashDays::default(),
        gateway: "resend",
        version: "0.2.7",
    }
}

pub fn gateway() -> (Arc<Gateway>, Fakes) {
    let fakes = Fakes {
        platform: Arc::new(FakePlatform::new(at("2026-03-04T12:00:00Z"))),
        accounts: Arc::default(),
        oauth: Arc::default(),
        subscriptions: Arc::default(),
        changes: Arc::default(),
        mail: Arc::default(),
        calendar: Arc::default(),
        contacts: Arc::default(),
        drive: Arc::default(),
    };
    let gateway = Arc::new(Gateway {
        settings: settings(),
        platform: fakes.platform.clone(),
        slugger: Arc::new(FakeSlugger),
        accounts: fakes.accounts.clone(),
        oauth: fakes.oauth.clone(),
        subscriptions: fakes.subscriptions.clone(),
        changes: fakes.changes.clone(),
        mail: Some(fakes.mail.clone()),
        drive: Some(fakes.drive.clone()),
        calendar: Some(fakes.calendar.clone()),
        contacts: Some(fakes.contacts.clone()),
    });
    (gateway, fakes)
}

#[derive(Debug)]
pub struct Answer {
    pub status: axum::http::StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Bytes,
}

impl Answer {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.body.to_vec()).unwrap()
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .get(name)
            .map(|value| value.to_str().unwrap().to_owned())
    }
}

pub fn call(gateway: &Arc<Gateway>, request: axum::http::Request<axum::body::Body>) -> Answer {
    use tower::ServiceExt;
    let router = crate::router::build_router(Arc::clone(gateway));
    let response = block_on(router.oneshot(request)).unwrap();
    let (parts, body) = response.into_parts();
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: block_on(axum::body::to_bytes(body, usize::MAX)).unwrap(),
    }
}

pub fn json_request(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
) -> axum::http::Request<axum::body::Body> {
    let mut builder = axum::http::Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(axum::body::Body::empty()).unwrap(),
    }
}

pub fn form_request(
    uri: &str,
    form: &[(&str, &str)],
    cookie: Option<&str>,
) -> axum::http::Request<axum::body::Body> {
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let mut builder = axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    builder.body(axum::body::Body::from(encoded)).unwrap()
}

pub const ACCOUNT_TOKEN: &str = "mga_ana-full-access";
pub const CLIENT_TOKEN: &str = "mgc_lantern-client";

pub fn client(fakes: &Fakes, push: bool) -> ClientId {
    let client: ClientId = id("client-lantern");
    block_on(fakes.oauth.create_client(Client {
        id: client.clone(),
        name: id("Lantern Metis"),
        domain: Some(id("metis.lanternworks.net")),
        redirect_uri: Some(id("https://metis.lanternworks.net/api/connect/gateway")),
        push,
        secret: token::hash("mgs_lantern-secret"),
        created_at: at("2026-03-01T07:00:00Z"),
    }))
    .unwrap();
    client
}

pub fn signed_in_account(fakes: &Fakes) -> (AccountId, ClientId) {
    let account = fakes
        .accounts
        .add("ana.rivas", Some("Ana Rivas"), Some("glaze-and-fire-2026"));
    let client = client(fakes, true);
    fakes.oauth.issue_access(
        &client,
        &account,
        "mail drive calendar contacts",
        ACCOUNT_TOKEN,
    );
    fakes.oauth.issue_client_token(&client, CLIENT_TOKEN);
    (account, client)
}
