use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_db::{Database, DatabaseError, Row, Statement, Statements, Value};
use rusqlite::types::Value as SqliteValue;
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior, ffi, params_from_iter};
use tokio::sync::Semaphore;
use tokio::task::JoinError;

static STATEMENTS: Statements = metis_gateway_db::sqlite::STATEMENTS;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum SqliteError {
    #[error("the database file cannot be opened")]
    Open(#[source] rusqlite::Error),
    #[error("the database file keeps journal mode {0} instead of write-ahead logging")]
    Journal(String),
    #[error("a connection was left unusable by a panic")]
    Poisoned,
    #[error("no reader connection was free")]
    NoReader,
    #[error("the database task stopped")]
    Stopped(#[from] JoinError),
    #[error("a row count does not fit in 64 bits")]
    Count,
    #[error(transparent)]
    Sqlite(rusqlite::Error),
}

#[derive(Debug, Clone)]
pub struct SqliteDatabase {
    pool: Arc<Pool>,
}

#[derive(Debug)]
struct Pool {
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    free: Arc<Semaphore>,
}

enum Read {
    Rows(Vec<Row>),
    Write,
}

impl SqliteDatabase {
    pub fn open(path: impl AsRef<Path>, readers: NonZeroUsize) -> Result<Self, SqliteError> {
        let path = path.as_ref();
        let writer = Connection::open(path).map_err(SqliteError::Open)?;
        writer
            .busy_timeout(BUSY_TIMEOUT)
            .map_err(SqliteError::Open)?;
        let journal: String = writer
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
            .map_err(SqliteError::Open)?;
        if !journal.eq_ignore_ascii_case("wal") {
            return Err(SqliteError::Journal(journal));
        }
        writer
            .pragma_update(None, "synchronous", "NORMAL")
            .map_err(SqliteError::Open)?;
        writer
            .pragma_update(None, "foreign_keys", true)
            .map_err(SqliteError::Open)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI;
        let readers = (0..readers.get())
            .map(|_| {
                let reader = Connection::open_with_flags(path, flags)?;
                reader.busy_timeout(BUSY_TIMEOUT)?;
                Ok(reader)
            })
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(SqliteError::Open)?;
        tracing::debug!(path = %path.display(), readers = readers.len(), "the database file was opened");
        let free = Arc::new(Semaphore::new(readers.len()));
        Ok(Self {
            pool: Arc::new(Pool {
                writer: Mutex::new(writer),
                readers: Mutex::new(readers),
                free,
            }),
        })
    }

    async fn on_writer<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T, DatabaseError> + Send + 'static,
    ) -> Result<T, DatabaseError> {
        let pool = Arc::clone(&self.pool);
        tokio::task::spawn_blocking(move || work(&mut *pool.writer()?))
            .await
            .map_err(|error| failure(SqliteError::Stopped(error)))?
    }
}

impl Pool {
    fn writer(&self) -> Result<MutexGuard<'_, Connection>, DatabaseError> {
        self.writer
            .lock()
            .map_err(|_| failure(SqliteError::Poisoned))
    }

    fn take_reader(&self) -> Result<Connection, DatabaseError> {
        self.readers
            .lock()
            .map_err(|_| failure(SqliteError::Poisoned))?
            .pop()
            .ok_or_else(|| failure(SqliteError::NoReader))
    }

    fn return_reader(&self, reader: Connection) -> Result<(), DatabaseError> {
        self.readers
            .lock()
            .map_err(|_| failure(SqliteError::Poisoned))?
            .push(reader);
        Ok(())
    }
}

#[async_trait]
impl Database for SqliteDatabase {
    fn statements(&self) -> &'static Statements {
        &STATEMENTS
    }

    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError> {
        let permit = Arc::clone(&self.pool.free)
            .acquire_owned()
            .await
            .map_err(|_| failure(SqliteError::NoReader))?;
        let pool = Arc::clone(&self.pool);
        tokio::task::spawn_blocking(move || {
            let reader = pool.take_reader()?;
            let read = read(&reader, &statement);
            pool.return_reader(reader)?;
            drop(permit);
            match read? {
                Read::Rows(rows) => Ok(rows),
                Read::Write => rows(&*pool.writer()?, &statement),
            }
        })
        .await
        .map_err(|error| failure(SqliteError::Stopped(error)))?
    }

    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError> {
        self.on_writer(move |writer| changed(writer, &statement))
            .await
    }

    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError> {
        self.on_writer(move |writer| {
            let transaction = writer
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(database_error)?;
            let counts = statements
                .iter()
                .map(|statement| changed(&transaction, statement))
                .collect::<Result<Vec<_>, _>>()?;
            transaction.commit().map_err(database_error)?;
            Ok(counts)
        })
        .await
    }
}

fn read(connection: &Connection, statement: &Statement) -> Result<Read, DatabaseError> {
    let prepared = connection
        .prepare_cached(&statement.sql)
        .map_err(database_error)?;
    if !prepared.readonly() {
        return Ok(Read::Write);
    }
    drop(prepared);
    rows(connection, statement).map(Read::Rows)
}

fn rows(connection: &Connection, statement: &Statement) -> Result<Vec<Row>, DatabaseError> {
    let mut prepared = connection
        .prepare_cached(&statement.sql)
        .map_err(database_error)?;
    let columns = prepared.column_count();
    let mut found = prepared
        .query(params_from_iter(statement.params.iter().map(to_sqlite)))
        .map_err(database_error)?;
    let mut rows = Vec::new();
    while let Some(row) = found.next().map_err(database_error)? {
        let values = (0..columns)
            .map(|index| row.get::<_, SqliteValue>(index).map(from_sqlite))
            .collect::<Result<Vec<_>, _>>()
            .map_err(database_error)?;
        rows.push(Row::new(values));
    }
    Ok(rows)
}

fn changed(connection: &Connection, statement: &Statement) -> Result<u64, DatabaseError> {
    let count = connection
        .prepare_cached(&statement.sql)
        .map_err(database_error)?
        .execute(params_from_iter(statement.params.iter().map(to_sqlite)))
        .map_err(database_error)?;
    u64::try_from(count).map_err(|_| failure(SqliteError::Count))
}

fn to_sqlite(value: &Value) -> SqliteValue {
    match value {
        Value::Null => SqliteValue::Null,
        Value::Integer(value) => SqliteValue::Integer(*value),
        Value::Real(value) => SqliteValue::Real(*value),
        Value::Text(value) => SqliteValue::Text(value.clone()),
        Value::Blob(value) => SqliteValue::Blob(value.clone()),
    }
}

fn from_sqlite(value: SqliteValue) -> Value {
    match value {
        SqliteValue::Null => Value::Null,
        SqliteValue::Integer(value) => Value::Integer(value),
        SqliteValue::Real(value) => Value::Real(value),
        SqliteValue::Text(value) => Value::Text(value),
        SqliteValue::Blob(value) => Value::Blob(value),
    }
}

fn database_error(error: rusqlite::Error) -> DatabaseError {
    match (
        error.sqlite_error_code(),
        error.sqlite_extended_error_code(),
    ) {
        (
            _,
            Some(
                ffi::SQLITE_CONSTRAINT_UNIQUE
                | ffi::SQLITE_CONSTRAINT_PRIMARYKEY
                | ffi::SQLITE_CONSTRAINT_ROWID,
            ),
        ) => {
            tracing::debug!(error = %Chain(&error), "a row was already there");
            DatabaseError::Unique
        }
        (_, Some(ffi::SQLITE_CONSTRAINT_FOREIGNKEY)) => {
            tracing::debug!(error = %Chain(&error), "a reference was refused");
            DatabaseError::Reference
        }
        (Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked), _) => {
            tracing::debug!(error = %Chain(&error), "the database was busy");
            DatabaseError::Busy
        }
        _ => failure(SqliteError::Sqlite(error)),
    }
}

fn failure(error: SqliteError) -> DatabaseError {
    DatabaseError::Backend(BackendError::new(error))
}
