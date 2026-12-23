use jiff::Timestamp;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::contacts::{
    Contact, ContactCard, ContactTerm, ContactsError, ETag, Group, LookupEmails,
};
use metis_gateway_contract::id::{AccountId, ContactId, GroupId};
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::search::SearchQuery;

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Statement, Value};
use crate::encode;
use crate::search;
use crate::sql::{Sql, first, json_list, search_failed};

const ANY_VERSION: &str = "*";

#[derive(Debug, Clone, Copy)]
pub struct SqlContacts<'a> {
    pub(crate) sql: &'a Sql,
}

fn stored<T: TryFrom<String>>(value: String, what: &'static str) -> Result<T, DatabaseError> {
    T::try_from(value).map_err(|_| DatabaseError::Stored(what))
}

fn contact(row: &Row) -> Result<Contact, DatabaseError> {
    Ok(Contact {
        id: stored(row.text(1)?, "a contact id")?,
        etag: stored::<ETag>(row.integer(2)?.to_string(), "an etag")?,
        card: encode::card_from(&row.text(4)?)?,
        updated_at: row.timestamp(5)?,
    })
}

fn name_key(row: &Row) -> Result<Vec<String>, DatabaseError> {
    Ok(vec![row.text(3)?, row.integer(0)?.to_string()])
}

fn after(cursor: Option<&Cursor>) -> Option<(String, i64)> {
    match cursor::start(cursor, 2) {
        Start::First => Some((String::new(), -1)),
        Start::After(parts) => Some((parts.first()?.clone(), cursor::integer(parts.get(1)?)?)),
        Start::Unreadable => None,
    }
}

fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn card_params(card: &ContactCard, updated_at: Timestamp) -> Vec<Value> {
    let name = &card.name;
    vec![
        Value::from(name.display.as_str()),
        Value::from(encode::card(card)),
        Value::from(updated_at),
        Value::from(joined([
            Some(name.display.clone()),
            name.given.clone(),
            name.middle.clone(),
            name.family.clone(),
            card.nickname.clone(),
        ])),
        Value::from(joined(
            card.emails
                .iter()
                .map(|email| Some(email.address.as_str().to_owned())),
        )),
        Value::from(joined(
            card.phones.iter().map(|phone| Some(phone.value.clone())),
        )),
        Value::from(joined([
            card.organization.clone(),
            card.department.clone(),
            card.title.clone(),
        ])),
    ]
}

fn version_of(etag: &ETag) -> Option<i64> {
    etag.as_str().trim_matches('"').parse().ok()
}

fn named(error: DatabaseError) -> ContactsError {
    match error {
        DatabaseError::Constraint => ContactsError::GroupNameTaken,
        error => error.into(),
    }
}

impl SqlContacts<'_> {
    pub async fn list(
        &self,
        account: &AccountId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError> {
        let Some((name, seq)) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().contacts.list,
                vec![
                    Value::from(account.as_str()),
                    Value::from(name),
                    Value::from(seq),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            contact,
            name_key,
        )?)
    }

    pub async fn get(&self, account: &AccountId, id: &ContactId) -> Result<Contact, ContactsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().contacts.get,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        Ok(contact(&first(rows).ok_or(ContactsError::NotFound)?)?)
    }

    async fn check_groups(
        &self,
        account: &AccountId,
        groups: &[GroupId],
    ) -> Result<(), ContactsError> {
        let mut wanted: Vec<&str> = groups.iter().map(GroupId::as_str).collect();
        wanted.sort_unstable();
        wanted.dedup();
        if wanted.is_empty() {
            return Ok(());
        }
        let rows = self
            .sql
            .query(
                self.sql.statements().contacts.group_exists,
                vec![
                    Value::from(account.as_str()),
                    Value::from(json_list(&wanted)),
                ],
            )
            .await?;
        let found = first(rows).map_or(Ok(0), |row| row.integer(0))?;
        if usize::try_from(found).ok() == Some(wanted.len()) {
            Ok(())
        } else {
            Err(ContactsError::GroupNotFound)
        }
    }

    fn children(
        self,
        account: &AccountId,
        id: &ContactId,
        card: &ContactCard,
        version: i64,
    ) -> Vec<Statement> {
        let statements = &self.sql.statements().contacts;
        let mut batch = Vec::new();
        for email in &card.emails {
            batch.push(Statement::new(
                statements.insert_email,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(email.address.folded()),
                    Value::from(version),
                ],
            ));
        }
        for group in &card.groups {
            batch.push(Statement::new(
                statements.insert_member,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(group.as_str()),
                    Value::from(version),
                ],
            ));
        }
        batch
    }

    pub async fn create(
        &self,
        account: &AccountId,
        id: &ContactId,
        card: ContactCard,
        now: Timestamp,
    ) -> Result<Contact, ContactsError> {
        self.check_groups(account, &card.groups).await?;
        let mut params = vec![Value::from(account.as_str()), Value::from(id.as_str())];
        params.extend(card_params(&card, now));
        let mut batch = vec![Statement::new(
            self.sql.statements().contacts.insert,
            params,
        )];
        batch.extend(self.children(account, id, &card, 1));
        self.sql.batch(batch).await?;
        Ok(Contact {
            id: id.clone(),
            etag: stored::<ETag>("1".to_owned(), "an etag")?,
            card,
            updated_at: now,
        })
    }

    async fn current(
        &self,
        account: &AccountId,
        id: &ContactId,
        if_match: &ETag,
    ) -> Result<i64, ContactsError> {
        let found = self.get(account, id).await?;
        let version = version_of(&found.etag).ok_or(ContactsError::EtagMismatch)?;
        if if_match.as_str() == ANY_VERSION || version_of(if_match) == Some(version) {
            Ok(version)
        } else {
            Err(ContactsError::EtagMismatch)
        }
    }

    pub async fn replace(
        &self,
        account: &AccountId,
        id: &ContactId,
        card: ContactCard,
        if_match: &ETag,
        now: Timestamp,
    ) -> Result<Contact, ContactsError> {
        let statements = &self.sql.statements().contacts;
        self.check_groups(account, &card.groups).await?;
        let version = self.current(account, id, if_match).await?;
        let next = version + 1;
        let mut params = vec![Value::from(account.as_str()), Value::from(id.as_str())];
        params.extend(card_params(&card, now));
        params.push(Value::from(version));
        let owner = vec![
            Value::from(account.as_str()),
            Value::from(id.as_str()),
            Value::from(next),
        ];
        let mut batch = vec![
            Statement::new(statements.replace, params),
            Statement::new(statements.delete_emails, owner.clone()),
            Statement::new(statements.delete_members, owner),
        ];
        batch.extend(self.children(account, id, &card, next));
        let changed = self.sql.batch(batch).await?;
        if changed.first().copied().unwrap_or(0) == 0 {
            return Err(ContactsError::EtagMismatch);
        }
        Ok(Contact {
            id: id.clone(),
            etag: stored::<ETag>(next.to_string(), "an etag")?,
            card,
            updated_at: now,
        })
    }

    pub async fn delete(
        &self,
        account: &AccountId,
        id: &ContactId,
        if_match: &ETag,
    ) -> Result<(), ContactsError> {
        let statements = &self.sql.statements().contacts;
        let version = self.current(account, id, if_match).await?;
        let gone = vec![
            Value::from(account.as_str()),
            Value::from(id.as_str()),
            Value::from(0_i64),
        ];
        let changed = self
            .sql
            .batch(vec![
                Statement::new(
                    statements.delete,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(id.as_str()),
                        Value::from(version),
                    ],
                ),
                Statement::new(statements.delete_emails, gone.clone()),
                Statement::new(statements.delete_members, gone),
            ])
            .await?;
        if changed.first().copied().unwrap_or(0) == 0 {
            return Err(ContactsError::EtagMismatch);
        }
        Ok(())
    }

    pub async fn lookup(
        &self,
        account: &AccountId,
        emails: &LookupEmails,
    ) -> Result<Vec<Contact>, ContactsError> {
        let addresses: Vec<String> = emails.as_slice().iter().map(EmailAddress::folded).collect();
        let rows = self
            .sql
            .query(
                self.sql.statements().contacts.lookup,
                vec![
                    Value::from(account.as_str()),
                    Value::from(json_list(&addresses)),
                ],
            )
            .await?;
        Ok(rows.iter().map(contact).collect::<Result<_, _>>()?)
    }

    pub async fn groups(&self, account: &AccountId) -> Result<Vec<Group>, ContactsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().contacts.groups,
                vec![Value::from(account.as_str())],
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                Ok(Group {
                    id: stored(row.text(0)?, "a group id")?,
                    name: stored(row.text(1)?, "a group name")?,
                })
            })
            .collect::<Result<_, DatabaseError>>()?)
    }

    pub async fn create_group(
        &self,
        account: &AccountId,
        id: &GroupId,
        name: ShortName,
    ) -> Result<Group, ContactsError> {
        self.sql
            .execute(
                self.sql.statements().contacts.insert_group,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(name.as_str()),
                ],
            )
            .await
            .map_err(named)?;
        Ok(Group {
            id: id.clone(),
            name,
        })
    }

    pub async fn rename_group(
        &self,
        account: &AccountId,
        id: &GroupId,
        name: ShortName,
    ) -> Result<Group, ContactsError> {
        let renamed = self
            .sql
            .execute(
                self.sql.statements().contacts.rename_group,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(name.as_str()),
                ],
            )
            .await
            .map_err(named)?;
        if renamed == 0 {
            return Err(ContactsError::GroupNotFound);
        }
        Ok(Group {
            id: id.clone(),
            name,
        })
    }

    pub async fn delete_group(
        &self,
        account: &AccountId,
        id: &GroupId,
        now: Timestamp,
    ) -> Result<Vec<ContactId>, ContactsError> {
        let statements = &self.sql.statements().contacts;
        let group = || vec![Value::from(account.as_str()), Value::from(id.as_str())];
        let members = self
            .sql
            .query(statements.members, group())
            .await?
            .iter()
            .map(|row| stored(row.text(0)?, "a contact id"))
            .collect::<Result<_, DatabaseError>>()?;
        let mut leaving = group();
        leaving.push(Value::from(now));
        let changed = self
            .sql
            .batch(vec![
                Statement::new(statements.delete_group, group()),
                Statement::new(statements.leave_group, leaving),
                Statement::new(statements.clear_group, group()),
            ])
            .await?;
        if changed.first().copied().unwrap_or(0) == 0 {
            return Err(ContactsError::GroupNotFound);
        }
        Ok(members)
    }

    pub async fn search(
        &self,
        account: &AccountId,
        query: &SearchQuery<ContactTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError> {
        let Some((name, seq)) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let plan = search::contacts(
            query,
            account.as_str(),
            &name,
            seq,
            i64::from(limit.get()) + 1,
        )
        .map_err(search_failed)?;
        let statement = (self.sql.statements().search)(&plan);
        let rows = self.sql.query_statement(statement).await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            contact,
            name_key,
        )?)
    }

    pub async fn purge(&self, account: &AccountId) -> Result<(), ContactsError> {
        let statements = &self.sql.statements().contacts;
        let id = Value::from(account.as_str());
        self.sql
            .batch(
                [
                    statements.purge_emails,
                    statements.purge_members,
                    statements.purge_groups,
                    statements.purge,
                ]
                .into_iter()
                .map(|sql| Statement::new(sql, vec![id.clone()]))
                .collect(),
            )
            .await?;
        Ok(())
    }
}
