use jiff::Timestamp;
use metis_gateway_contract::address::HeaderText;
use metis_gateway_contract::body::MediaType;
use metis_gateway_contract::id::{AccountId, UploadId};
use metis_gateway_contract::mail::MailError;

use super::SqlMail;
use crate::database::{DatabaseError, Row, Value};
use crate::drive::UnfinishedUpload;
use crate::sql::{count, size};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentUpload {
    pub filename: HeaderText,
    pub media_type: MediaType,
    pub size: u64,
    pub blob_key: String,
    pub parts_id: String,
    pub part_size: u64,
    pub part_count: u32,
    pub completed: bool,
}

fn upload(row: &Row) -> Result<AttachmentUpload, DatabaseError> {
    Ok(AttachmentUpload {
        filename: row.parsed(0)?,
        media_type: row.parsed(1)?,
        size: size(row.integer(2)?)?,
        blob_key: row.text(3)?,
        parts_id: row.text(4)?,
        part_size: size(row.integer(5)?)?,
        part_count: u32::try_from(row.integer(6)?)
            .map_err(|_| DatabaseError::Stored("a part count"))?,
        completed: row.boolean(7)?,
    })
}

fn ended(rows: &[Row]) -> Result<Vec<UnfinishedUpload>, DatabaseError> {
    rows.iter()
        .map(|row| {
            Ok(UnfinishedUpload {
                blob_key: row.text(0)?,
                parts_id: row.text(1)?,
            })
        })
        .collect()
}

fn owned(account: &AccountId, id: &UploadId) -> Vec<Value> {
    vec![Value::from(account.as_str()), Value::from(id.as_str())]
}

impl SqlMail<'_> {
    pub async fn start_upload(
        &self,
        account: &AccountId,
        id: &UploadId,
        upload: &AttachmentUpload,
        now: Timestamp,
    ) -> Result<(), MailError> {
        let mut params = owned(account, id);
        params.extend([
            Value::from(upload.filename.as_str()),
            Value::from(upload.media_type.as_str()),
            Value::from(count(upload.size)?),
            Value::from(upload.blob_key.as_str()),
            Value::from(upload.parts_id.as_str()),
            Value::from(count(upload.part_size)?),
            Value::from(upload.part_count),
            Value::from(now),
        ]);
        self.sql
            .execute(self.sql.statements().mail.insert_upload, params)
            .await?;
        Ok(())
    }

    pub async fn upload(
        &self,
        account: &AccountId,
        id: &UploadId,
    ) -> Result<AttachmentUpload, MailError> {
        let rows = self
            .sql
            .query(self.sql.statements().mail.upload, owned(account, id))
            .await?;
        let row = rows.first().ok_or(MailError::UploadNotFound)?;
        Ok(upload(row)?)
    }

    pub async fn record_part(
        &self,
        account: &AccountId,
        id: &UploadId,
        number: u32,
        etag: &str,
    ) -> Result<(), MailError> {
        let mut params = owned(account, id);
        params.extend([Value::from(number), Value::from(etag)]);
        self.sql
            .execute(self.sql.statements().mail.record_part, params)
            .await
            .map_err(|error| match error {
                DatabaseError::Reference => MailError::UploadNotFound,
                error => error.into(),
            })?;
        Ok(())
    }

    pub async fn recorded_parts(
        &self,
        account: &AccountId,
        id: &UploadId,
    ) -> Result<Vec<(u32, String)>, MailError> {
        let rows = self
            .sql
            .query(self.sql.statements().mail.parts, owned(account, id))
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                let number = u32::try_from(row.integer(0)?)
                    .map_err(|_| DatabaseError::Stored("a part number"))?;
                Ok::<_, DatabaseError>((number, row.text(1)?))
            })
            .collect::<Result<_, _>>()?)
    }

    async fn touch(
        &self,
        sql: &'static str,
        account: &AccountId,
        id: &UploadId,
        now: Timestamp,
    ) -> Result<(), MailError> {
        let mut params = owned(account, id);
        params.push(Value::from(now));
        if self.sql.execute(sql, params).await? == 0 {
            return Err(MailError::UploadNotFound);
        }
        Ok(())
    }

    pub async fn complete_upload(
        &self,
        account: &AccountId,
        id: &UploadId,
        now: Timestamp,
    ) -> Result<(), MailError> {
        let sql = self.sql.statements().mail.complete_upload;
        self.touch(sql, account, id, now).await
    }

    pub async fn use_upload(
        &self,
        account: &AccountId,
        id: &UploadId,
        now: Timestamp,
    ) -> Result<(), MailError> {
        let sql = self.sql.statements().mail.use_upload;
        self.touch(sql, account, id, now).await
    }

    pub async fn delete_upload(
        &self,
        account: &AccountId,
        id: &UploadId,
    ) -> Result<Vec<UnfinishedUpload>, MailError> {
        let sql = self.sql.statements().mail.delete_upload;
        let deleted = ended(&self.sql.query(sql, owned(account, id)).await?)?;
        if deleted.is_empty() {
            return Err(MailError::UploadNotFound);
        }
        Ok(deleted)
    }

    pub async fn delete_uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<Vec<UnfinishedUpload>, MailError> {
        let params = vec![Value::from(account.as_str()), Value::from(before)];
        let sql = self.sql.statements().mail.delete_uploads_before;
        Ok(ended(&self.sql.query(sql, params).await?)?)
    }

    pub async fn purge_uploads(
        &self,
        account: &AccountId,
    ) -> Result<Vec<UnfinishedUpload>, MailError> {
        let params = vec![Value::from(account.as_str())];
        let sql = self.sql.statements().mail.purge_uploads;
        Ok(ended(&self.sql.query(sql, params).await?)?)
    }
}
