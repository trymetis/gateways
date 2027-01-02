mod uploads;

use std::collections::HashMap;

use jiff::Timestamp;
use metis_gateway_contract::address::{EmailAddress, HeaderText, Mailbox};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::id::{AccountId, AttachmentId, MessageId, ThreadId};
use metis_gateway_contract::mail::{
    DeletedMarker, Delivery, Flags, Folder, HeaderBlock, HeaderName, MailError, MailTerm, Message,
    MessageBody, MessageFolder, MessageHead, MessageHeader, MessageIdHeader, MessageIds,
    MessageSummary, ParsedMail, Placement, StoredAttachment, Thread, ThreadSummary,
};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::search::SearchQuery;

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Statement, Value};
use crate::encode::{mailbox_text, mailboxes_text, name};
use crate::search;
use crate::sql::{Sql, count, json_list, size};
use crate::statements::After;

pub use self::uploads::AttachmentUpload;

pub const MAX_IDS_PAGE: i64 = 1000;

#[derive(Debug, Clone, Copy)]
pub struct NewMail<'a> {
    pub parsed: &'a ParsedMail,
    pub placement: &'a Placement,
    pub raw_key: &'a str,
    pub raw_size: u64,
    pub provider_id: Option<&'a str>,
    pub filed_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedMessage {
    pub id: MessageId,
    pub folder: Folder,
    pub raw_key: String,
    pub thread: ThreadId,
}

#[derive(Debug, Clone, Copy)]
pub struct SqlMail<'a> {
    pub(crate) sql: &'a Sql,
}

fn summary(row: &Row) -> Result<MessageSummary, DatabaseError> {
    Ok(MessageSummary {
        id: row.parsed(1)?,
        thread: row.parsed(2)?,
        folder: row.parsed(3)?,
        head: MessageHead {
            from: row.json(4)?,
            to: row.json(5)?,
            subject: row.parsed(6)?,
        },
        snippet: row.text(7)?,
        date: row.timestamp(8)?,
        read: row.boolean(9)?,
        starred: row.boolean(10)?,
        has_attachments: row.boolean(11)?,
    })
}

fn message(row: &Row, attachments: Vec<StoredAttachment>) -> Result<Message, DatabaseError> {
    Ok(Message {
        summary: summary(row)?,
        body: MessageBody {
            cc: row.json(12)?,
            bcc: row.json(13)?,
            reply_to: row.json(14)?,
            html: row.optional_text(15)?,
            text: row.optional_text(16)?,
            in_reply_to: row.optional_parsed(17)?,
            references: row.json(18)?,
        },
        attachments,
        received_at: row.optional_timestamp(19)?,
        message_id_header: row.optional_parsed(20)?,
        unsubscribe: row.optional_json(21)?,
        delivery: row.optional_json(22)?,
        delivered_to: row.json(23)?,
    })
}

fn attachment(row: &Row) -> Result<(String, StoredAttachment), DatabaseError> {
    Ok((
        row.text(0)?,
        StoredAttachment {
            id: row.parsed(1)?,
            filename: row.optional_parsed(2)?,
            media_type: row.parsed(3)?,
            content_id: row.optional_parsed(4)?,
            inline: row.boolean(5)?,
            size: size(row.integer(6)?)?,
        },
    ))
}

fn after(cursor: Option<&Cursor>) -> Option<After> {
    match cursor::start(cursor, 2) {
        Start::First => Some(After {
            key: i64::MAX,
            seq: i64::MAX,
        }),
        Start::After(parts) => Some(After {
            key: cursor::integer(parts.first()?)?,
            seq: cursor::integer(parts.get(1)?)?,
        }),
        Start::Unreadable => None,
    }
}

fn date_key(row: &Row, date: usize) -> Result<Vec<String>, DatabaseError> {
    Ok(vec![
        row.integer(date)?.to_string(),
        row.integer(0)?.to_string(),
    ])
}

fn message_params(
    account: &AccountId,
    id: &MessageId,
    thread: &ThreadId,
    mail: NewMail<'_>,
) -> Result<Vec<Value>, DatabaseError> {
    let parsed = mail.parsed;
    let head = &parsed.head;
    let body = &parsed.body;
    let filenames = parsed
        .attachments
        .iter()
        .filter_map(|attachment| attachment.filename.as_ref().map(HeaderText::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    let search_body = body
        .text
        .as_deref()
        .or(body.html.as_deref())
        .unwrap_or_default()
        .to_owned();
    Ok(vec![
        Value::from(account.as_str()),
        Value::from(id.as_str()),
        Value::from(thread.as_str()),
        Value::from(parsed.thread_key.as_ref().map(MessageIdHeader::as_str)),
        Value::from(name(mail.placement.folder)),
        Value::from(serde_json::to_string(&head.from)?),
        Value::from(serde_json::to_string(&head.to)?),
        Value::from(head.subject.as_str()),
        Value::from(parsed.snippet.as_str()),
        Value::from(
            parsed
                .date
                .or(mail.placement.received_at)
                .unwrap_or(Timestamp::UNIX_EPOCH),
        ),
        Value::from(mail.placement.read),
        Value::from(mail.placement.starred),
        Value::from(!parsed.attachments.is_empty()),
        Value::from(serde_json::to_string(&body.cc)?),
        Value::from(serde_json::to_string(&body.bcc)?),
        Value::from(serde_json::to_string(&body.reply_to)?),
        Value::from(body.html.clone()),
        Value::from(body.text.clone()),
        Value::from(body.in_reply_to.as_ref().map(MessageIdHeader::as_str)),
        Value::from(serde_json::to_string(&body.references)?),
        Value::from(mail.placement.received_at),
        Value::from(
            parsed
                .message_id_header
                .as_ref()
                .map(MessageIdHeader::as_str),
        ),
        Value::from(
            parsed
                .unsubscribe
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
        ),
        Value::Null,
        Value::from(serde_json::to_string(&parsed.header_block)?),
        Value::from(mail.raw_key),
        Value::from(mail.provider_id),
        Value::from(mailbox_text(&head.from)),
        Value::from(mailboxes_text(&head.to)),
        Value::from(mailboxes_text(&body.cc)),
        Value::from(search_body),
        Value::from(filenames),
        Value::from(serde_json::to_string(&mail.placement.delivered_to)?),
        Value::from(mail.filed_at),
        Value::from(count(mail.raw_size)?),
    ])
}

fn attachment_statements(
    sql: &'static str,
    account: &AccountId,
    id: &MessageId,
    parsed: &ParsedMail,
) -> Result<Vec<Statement>, DatabaseError> {
    parsed
        .attachments
        .iter()
        .enumerate()
        .map(|(index, attachment)| {
            let position = i64::try_from(index + 1)
                .map_err(|_| DatabaseError::Stored("an attachment position"))?;
            Ok(Statement::new(
                sql,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(position.to_string()),
                    Value::from(position),
                    Value::from(attachment.filename.as_ref().map(HeaderText::as_str)),
                    Value::from(attachment.media_type.as_str()),
                    Value::from(attachment.content_id.as_ref().map(HeaderText::as_str)),
                    Value::from(attachment.inline),
                    Value::from(count(
                        u64::try_from(attachment.bytes.len()).unwrap_or(u64::MAX),
                    )?),
                ],
            ))
        })
        .collect()
}

fn ids_param(ids: &MessageIds) -> Value {
    Value::from(json_list(
        &ids.as_slice()
            .iter()
            .map(MessageId::as_str)
            .collect::<Vec<_>>(),
    ))
}

impl SqlMail<'_> {
    pub async fn list(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError> {
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.list,
                vec![
                    Value::from(account.as_str()),
                    Value::from(name(folder)),
                    Value::from(after.key),
                    Value::from(after.seq),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            summary,
            |row| date_key(row, 8),
        )?)
    }

    pub async fn ids(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
    ) -> Result<Page<MessageId>, MailError> {
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.ids,
                vec![
                    Value::from(account.as_str()),
                    Value::from(name(folder)),
                    Value::from(after.key),
                    Value::from(after.seq),
                    Value::from(MAX_IDS_PAGE + 1),
                ],
            )
            .await?;
        let wanted = usize::try_from(MAX_IDS_PAGE).unwrap_or(usize::MAX);
        Ok(cursor::page(
            &rows,
            wanted,
            |row| row.parsed(1),
            |row| date_key(row, 2),
        )?)
    }

    pub async fn lookup(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageSummary>, MailError> {
        Ok(self
            .sql
            .query(
                self.sql.statements().mail.lookup,
                vec![Value::from(account.as_str()), ids_param(ids)],
            )
            .await?
            .iter()
            .map(summary)
            .collect::<Result<_, DatabaseError>>()?)
    }

    pub async fn unread(&self, account: &AccountId, folder: Folder) -> Result<u64, MailError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.unread,
                vec![Value::from(account.as_str()), Value::from(name(folder))],
            )
            .await?;
        let counted = rows
            .first()
            .ok_or(DatabaseError::Stored("a count"))?
            .integer(0)?;
        Ok(u64::try_from(counted).map_err(|_| DatabaseError::Stored("a count"))?)
    }

    async fn attachments(
        &self,
        account: &AccountId,
        id: &MessageId,
    ) -> Result<Vec<StoredAttachment>, DatabaseError> {
        self.sql
            .query(
                self.sql.statements().mail.attachments,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?
            .iter()
            .map(|row| attachment(row).map(|(_, attachment)| attachment))
            .collect()
    }

    pub async fn get(&self, account: &AccountId, id: &MessageId) -> Result<Message, MailError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.get,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let row = rows.first().ok_or(MailError::NotFound)?;
        let attachments = self.attachments(account, id).await?;
        Ok(message(row, attachments)?)
    }

    pub async fn threads(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<ThreadSummary>, MailError> {
        let statements = &self.sql.statements().mail;
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let wanted = usize::from(limit.get());
        let rows = self
            .sql
            .query(
                statements.thread_page,
                vec![
                    Value::from(account.as_str()),
                    Value::from(name(folder)),
                    Value::from(after.key),
                    Value::from(after.seq),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        let page = cursor::page(
            &rows,
            wanted,
            |row| row.text(0),
            |row| {
                Ok(vec![
                    row.integer(1)?.to_string(),
                    row.integer(2)?.to_string(),
                ])
            },
        )?;
        if page.items.is_empty() {
            return Ok(Page {
                items: Vec::new(),
                next: page.next,
            });
        }
        let messages = self
            .sql
            .query(
                statements.thread_summaries,
                vec![
                    Value::from(account.as_str()),
                    Value::from(json_list(&page.items)),
                    Value::from(name(folder)),
                ],
            )
            .await?;
        let mut grouped: HashMap<String, Vec<MessageSummary>> = HashMap::new();
        for row in &messages {
            let found = summary(row)?;
            grouped
                .entry(found.thread.as_str().to_owned())
                .or_default()
                .push(found);
        }
        let items = page
            .items
            .iter()
            .filter_map(|thread| grouped.remove(thread))
            .map(|summaries| thread_summary(&summaries))
            .collect::<Result<Vec<_>, DatabaseError>>()?;
        Ok(Page {
            items,
            next: page.next,
        })
    }

    pub async fn thread(
        &self,
        account: &AccountId,
        thread: &ThreadId,
    ) -> Result<Thread, MailError> {
        let statements = &self.sql.statements().mail;
        let rows = self
            .sql
            .query(
                statements.thread_messages,
                vec![Value::from(account.as_str()), Value::from(thread.as_str())],
            )
            .await?;
        if rows.is_empty() {
            return Err(MailError::NotFound);
        }
        let ids: Vec<String> = rows
            .iter()
            .map(|row| row.text(1))
            .collect::<Result<_, _>>()?;
        let mut attachments: HashMap<String, Vec<StoredAttachment>> = HashMap::new();
        for row in self
            .sql
            .query(
                statements.attachments_of_many,
                vec![Value::from(account.as_str()), Value::from(json_list(&ids))],
            )
            .await?
        {
            let (message, found) = attachment(&row)?;
            attachments.entry(message).or_default().push(found);
        }
        let messages = rows
            .iter()
            .map(|row| {
                let id = row.text(1)?;
                message(row, attachments.remove(&id).unwrap_or_default())
            })
            .collect::<Result<_, DatabaseError>>()?;
        let deleted = self
            .sql
            .query(
                statements.markers,
                vec![Value::from(account.as_str()), Value::from(thread.as_str())],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(DeletedMarker {
                    date: row.timestamp(0)?,
                    deleted_at: row.timestamp(1)?,
                })
            })
            .collect::<Result<_, DatabaseError>>()?;
        Ok(Thread { messages, deleted })
    }

    pub async fn search(
        &self,
        account: &AccountId,
        query: &SearchQuery<MailTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError> {
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let plan = search::mail(query, account.as_str(), after, i64::from(limit.get()) + 1)
            .map_err(BackendError::new)?;
        let statement = (self.sql.statements().search)(&plan);
        let rows = self.sql.query_statement(statement).await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            summary,
            |row| date_key(row, 8),
        )?)
    }

    async fn find(
        &self,
        sql: &'static str,
        account: &AccountId,
        value: &str,
    ) -> Result<Option<MessageId>, MailError> {
        let rows = self
            .sql
            .query(sql, vec![Value::from(account.as_str()), Value::from(value)])
            .await?;
        Ok(rows.first().map(|row| row.parsed(0)).transpose()?)
    }

    pub async fn find_received(
        &self,
        account: &AccountId,
        header: &MessageIdHeader,
    ) -> Result<Option<MessageId>, MailError> {
        self.find(
            self.sql.statements().mail.find_received,
            account,
            header.as_str(),
        )
        .await
    }

    pub async fn find_by_provider_id(
        &self,
        account: &AccountId,
        provider_id: &str,
    ) -> Result<Option<MessageId>, MailError> {
        self.find(
            self.sql.statements().mail.find_by_provider_id,
            account,
            provider_id,
        )
        .await
    }

    pub async fn headers(
        &self,
        account: &AccountId,
        id: &MessageId,
        names: &[HeaderName],
    ) -> Result<Vec<MessageHeader>, MailError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.header_block,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let row = rows.first().ok_or(MailError::NotFound)?;
        let block: HeaderBlock = row.json(0)?;
        Ok(block
            .headers
            .into_iter()
            .filter(|header| names.is_empty() || names.contains(&header.name))
            .collect())
    }

    pub async fn store(
        &self,
        account: &AccountId,
        id: &MessageId,
        thread: &ThreadId,
        mail: NewMail<'_>,
    ) -> Result<(), MailError> {
        let statements = &self.sql.statements().mail;
        let mut batch = vec![Statement::new(
            statements.insert,
            message_params(account, id, thread, mail)?,
        )];
        batch.extend(attachment_statements(
            statements.insert_attachment,
            account,
            id,
            mail.parsed,
        )?);
        batch.extend(self.joined(account, id, mail.parsed));
        batch.extend(self.early_delivery(account, mail.provider_id));
        self.sql.batch(batch).await?;
        Ok(())
    }

    pub async fn replace(
        &self,
        account: &AccountId,
        id: &MessageId,
        mail: NewMail<'_>,
    ) -> Result<String, MailError> {
        let statements = &self.sql.statements().mail;
        let row = self
            .sql
            .query(
                statements.raw_key,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?
            .into_iter()
            .next()
            .ok_or(MailError::NotFound)?;
        let previous = row.text(0)?;
        let current: ThreadId = row.parsed(1)?;
        let mut batch = vec![
            Statement::new(
                statements.update,
                message_params(account, id, &current, mail)?,
            ),
            Statement::new(
                statements.delete_attachments,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            ),
        ];
        batch.extend(attachment_statements(
            statements.insert_attachment,
            account,
            id,
            mail.parsed,
        )?);
        batch.extend(self.joined(account, id, mail.parsed));
        batch.extend(self.early_delivery(account, mail.provider_id));
        batch.push(self.without_markers(account, &[current.to_string()]));
        self.sql.batch(batch).await?;
        Ok(previous)
    }

    pub async fn set_flags(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        flags: Flags,
    ) -> Result<(), MailError> {
        self.sql
            .execute(
                self.sql.statements().mail.set_flags,
                vec![
                    Value::from(account.as_str()),
                    ids_param(ids),
                    Value::from(flags.read),
                    Value::from(flags.starred),
                ],
            )
            .await?;
        Ok(())
    }

    async fn placed(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<DeletedMessage>, DatabaseError> {
        self.sql
            .query(
                self.sql.statements().mail.folders,
                vec![Value::from(account.as_str()), ids_param(ids)],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(DeletedMessage {
                    id: row.parsed(0)?,
                    folder: row.parsed(1)?,
                    raw_key: row.text(2)?,
                    thread: row.parsed(3)?,
                })
            })
            .collect()
    }

    pub async fn folders(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError> {
        Ok(self
            .placed(account, ids)
            .await?
            .into_iter()
            .map(|placed| MessageFolder {
                id: placed.id,
                folder: placed.folder,
            })
            .collect())
    }

    pub async fn move_to(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        folder: Folder,
        now: Timestamp,
    ) -> Result<Vec<MessageFolder>, MailError> {
        let previous = self.folders(account, ids).await?;
        self.sql
            .execute(
                self.sql.statements().mail.move_to,
                vec![
                    Value::from(account.as_str()),
                    ids_param(ids),
                    Value::from(name(folder)),
                    Value::from(now),
                ],
            )
            .await?;
        Ok(previous)
    }

    pub async fn empty_trash(
        &self,
        account: &AccountId,
        before: Timestamp,
        limit: Limit,
        now: Timestamp,
    ) -> Result<Vec<DeletedMessage>, MailError> {
        loop {
            let expired = self
                .sql
                .query(
                    self.sql.statements().mail.expired,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(before),
                        Value::from(i64::from(limit.get())),
                    ],
                )
                .await?
                .iter()
                .map(|row| row.parsed(0))
                .collect::<Result<Vec<_>, DatabaseError>>()?;
            let Ok(ids) = MessageIds::try_from(expired) else {
                return Ok(Vec::new());
            };
            let deleted = self.remove(account, &ids, Some(before), now).await?;
            if !deleted.is_empty() {
                return Ok(deleted);
            }
        }
    }

    fn without_markers(self, account: &AccountId, threads: &[String]) -> Statement {
        Statement::new(
            self.sql.statements().mail.drop_markers,
            vec![
                Value::from(account.as_str()),
                Value::from(json_list(threads)),
            ],
        )
    }

    pub async fn delete(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        now: Timestamp,
    ) -> Result<Vec<DeletedMessage>, MailError> {
        self.remove(account, ids, None, now).await
    }

    async fn remove(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        before: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<Vec<DeletedMessage>, MailError> {
        let statements = &self.sql.statements().mail;
        let mut deleted = self.placed(account, ids).await?;
        let threads: Vec<String> = deleted.iter().map(|gone| gone.thread.to_string()).collect();
        self.sql
            .batch(vec![
                Statement::new(
                    statements.keep_markers,
                    vec![
                        Value::from(account.as_str()),
                        ids_param(ids),
                        Value::from(now),
                        Value::from(before),
                    ],
                ),
                Statement::new(
                    statements.delete_many,
                    vec![
                        Value::from(account.as_str()),
                        ids_param(ids),
                        Value::from(before),
                    ],
                ),
                self.without_markers(account, &threads),
            ])
            .await?;
        if before.is_some() {
            let kept = self.placed(account, ids).await?;
            deleted.retain(|gone| kept.iter().all(|kept| kept.id != gone.id));
        }
        Ok(deleted)
    }

    pub async fn raw(&self, account: &AccountId, id: &MessageId) -> Result<String, MailError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.raw_key,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        Ok(rows.first().ok_or(MailError::NotFound)?.text(0)?)
    }

    pub async fn attachment(
        &self,
        account: &AccountId,
        id: &MessageId,
        attachment_id: &AttachmentId,
    ) -> Result<(StoredAttachment, String), MailError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.attachment,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(attachment_id.as_str()),
                ],
            )
            .await?;
        let Some(row) = rows.first() else {
            self.raw(account, id).await?;
            return Err(MailError::AttachmentNotFound);
        };
        let (_, found) = attachment(row)?;
        Ok((found, row.text(7)?))
    }

    pub async fn add_delivered_to(
        &self,
        account: &AccountId,
        id: &MessageId,
        address: &EmailAddress,
    ) -> Result<(), MailError> {
        self.sql
            .execute(
                self.sql.statements().mail.add_delivered_to,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(address.as_str()),
                ],
            )
            .await?;
        Ok(())
    }

    fn joined(self, account: &AccountId, id: &MessageId, mail: &ParsedMail) -> Option<Statement> {
        mail.thread_key.as_ref().map(|key| {
            Statement::new(
                self.sql.statements().mail.join_thread,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(key.as_str()),
                ],
            )
        })
    }

    fn early_delivery(self, account: &AccountId, provider_id: Option<&str>) -> Vec<Statement> {
        let statements = &self.sql.statements().mail;
        provider_id.map_or_else(Vec::new, |provider_id| {
            [statements.apply_delivery, statements.drop_delivery]
                .into_iter()
                .map(|sql| {
                    Statement::new(
                        sql,
                        vec![Value::from(account.as_str()), Value::from(provider_id)],
                    )
                })
                .collect()
        })
    }

    pub async fn record_delivery(
        &self,
        account: &AccountId,
        provider_id: &str,
        delivery: &Delivery,
    ) -> Result<Option<MessageId>, MailError> {
        let mut batch = vec![Statement::new(
            self.sql.statements().mail.keep_delivery,
            vec![
                Value::from(account.as_str()),
                Value::from(provider_id),
                Value::from(delivery.at),
                Value::from(serde_json::to_string(delivery).map_err(BackendError::new)?),
            ],
        )];
        batch.extend(self.early_delivery(account, Some(provider_id)));
        self.sql.batch(batch).await?;
        self.find_by_provider_id(account, provider_id).await
    }

    pub async fn assign_message_id(
        &self,
        account: &AccountId,
        id: &MessageId,
        previous_key: &str,
        mail: &ParsedMail,
        raw_key: &str,
        raw_size: u64,
    ) -> Result<bool, MailError> {
        let statements = &self.sql.statements().mail;
        let thread: ThreadId = self
            .sql
            .query(
                statements.raw_key,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?
            .first()
            .ok_or(MailError::NotFound)?
            .parsed(1)?;
        let mut batch = vec![Statement::new(
            statements.assign_message_id,
            vec![
                Value::from(account.as_str()),
                Value::from(id.as_str()),
                Value::from(previous_key),
                Value::from(mail.message_id_header.as_ref().map(MessageIdHeader::as_str)),
                Value::from(mail.thread_key.as_ref().map(MessageIdHeader::as_str)),
                Value::from(serde_json::to_string(&mail.header_block).map_err(BackendError::new)?),
                Value::from(raw_key),
                Value::from(count(raw_size)?),
            ],
        )];
        batch.extend(self.joined(account, id, mail));
        batch.push(self.without_markers(account, &[thread.to_string()]));
        let changed = self.sql.batch(batch).await?;
        Ok(changed.first().is_some_and(|rows| *rows > 0))
    }

    pub async fn used(&self, account: &AccountId) -> Result<u64, MailError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().mail.used,
                vec![Value::from(account.as_str())],
            )
            .await?;
        let used = rows
            .first()
            .map(|row| size(row.integer(0)?))
            .transpose()?
            .unwrap_or_default();
        Ok(used)
    }

    pub async fn purge(&self, account: &AccountId) -> Result<Vec<String>, MailError> {
        let statements = &self.sql.statements().mail;
        let keys = self
            .sql
            .query(statements.raw_keys, vec![Value::from(account.as_str())])
            .await?
            .iter()
            .map(|row| row.text(0))
            .collect::<Result<Vec<_>, _>>()?;
        self.sql
            .batch(vec![
                Statement::new(
                    statements.purge_deliveries,
                    vec![Value::from(account.as_str())],
                ),
                Statement::new(
                    statements.purge_markers,
                    vec![Value::from(account.as_str())],
                ),
                Statement::new(statements.purge, vec![Value::from(account.as_str())]),
            ])
            .await?;
        Ok(keys)
    }
}

fn thread_summary(summaries: &[MessageSummary]) -> Result<ThreadSummary, DatabaseError> {
    let latest = summaries
        .iter()
        .max_by_key(|summary| summary.date)
        .ok_or(DatabaseError::Stored("an empty thread"))?;
    let earliest = summaries
        .iter()
        .min_by_key(|summary| summary.date)
        .ok_or(DatabaseError::Stored("an empty thread"))?;
    let mut participants: Vec<Mailbox> = Vec::new();
    for summary in summaries {
        if !participants
            .iter()
            .any(|known| known.address == summary.head.from.address)
        {
            participants.push(summary.head.from.clone());
        }
    }
    Ok(ThreadSummary {
        id: latest.thread.clone(),
        subject: earliest.head.subject.clone(),
        snippet: latest.snippet.clone(),
        participants,
        latest_at: latest.date,
        messages: u32::try_from(summaries.len()).unwrap_or(u32::MAX),
        unread: u32::try_from(summaries.iter().filter(|summary| !summary.read).count())
            .unwrap_or(u32::MAX),
        starred: summaries.iter().any(|summary| summary.starred),
        has_attachments: summaries.iter().any(|summary| summary.has_attachments),
    })
}
