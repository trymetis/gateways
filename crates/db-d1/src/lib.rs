use metis_gateway_macros::DebugCustom;

use async_trait::async_trait;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_db::{Database, DatabaseError, Row, Statement, Statements, Value};
use worker::js_sys::{Array, ArrayBuffer, Uint8Array};
use worker::send::{SendFuture, SendWrapper};
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::{D1Database, D1PreparedStatement, D1Result};

static STATEMENTS: Statements = metis_gateway_db::sqlite::STATEMENTS;

const EXACT: i64 = 1 << 53;
const EXACT_NUMBER: f64 = 9_007_199_254_740_992.0;

#[derive(Debug, thiserror::Error)]
pub enum D1Error {
    #[error("{0}")]
    D1(String),
    #[error("the integer {0} is beyond the 53 bits a D1 number holds exactly")]
    Integer(i64),
    #[error("D1 returned a value that is not a row")]
    Row,
    #[error("D1 returned a column value of no SQLite type")]
    Column,
    #[error("D1 returned no row count")]
    Count,
}

#[derive(DebugCustom)]
#[debug(name_only)]
pub struct D1 {
    database: SendWrapper<D1Database>,
}

impl D1 {
    #[must_use]
    pub const fn new(database: D1Database) -> Self {
        Self {
            database: SendWrapper(database),
        }
    }

    fn prepare(&self, statement: &Statement) -> Result<D1PreparedStatement, DatabaseError> {
        let params = statement
            .params
            .iter()
            .map(to_js)
            .collect::<Result<Vec<_>, _>>()?;
        self.database
            .0
            .prepare(statement.sql.as_ref())
            .bind(&params)
            .map_err(|error| database_error(&error))
    }
}

#[async_trait]
impl Database for D1 {
    fn statements(&self) -> &'static Statements {
        &STATEMENTS
    }

    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError> {
        let prepared = self.prepare(&statement)?;
        let rows = SendFuture::new(async move { prepared.raw_js_value().await })
            .await
            .map_err(|error| database_error(&error))?;
        rows.into_iter().map(row).collect()
    }

    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError> {
        let prepared = self.prepare(&statement)?;
        let result = SendFuture::new(async move { prepared.run().await })
            .await
            .map_err(|error| database_error(&error))?;
        changes(&result)
    }

    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError> {
        let prepared = statements
            .iter()
            .map(|statement| self.prepare(statement))
            .collect::<Result<Vec<_>, _>>()?;
        let results = SendFuture::new(self.database.0.batch(prepared))
            .await
            .map_err(|error| database_error(&error))?;
        results.iter().map(changes).collect()
    }
}

fn to_js(value: &Value) -> Result<JsValue, DatabaseError> {
    Ok(match value {
        Value::Null => JsValue::NULL,
        Value::Integer(value) => JsValue::from_f64(number(*value)?),
        Value::Real(value) => JsValue::from_f64(*value),
        Value::Text(value) => JsValue::from_str(value),
        Value::Blob(value) => Uint8Array::from(value.as_slice()).into(),
    })
}

fn row(value: JsValue) -> Result<Row, DatabaseError> {
    let cells = value
        .dyn_into::<Array>()
        .map_err(|_| failure(D1Error::Row))?;
    cells
        .iter()
        .map(|cell| from_js(&cell))
        .collect::<Result<Vec<_>, _>>()
        .map(Row::new)
}

fn from_js(value: &JsValue) -> Result<Value, DatabaseError> {
    if value.is_null() || value.is_undefined() {
        return Ok(Value::Null);
    }
    if let Some(number) = value.as_f64() {
        return Ok(integer(number).map_or(Value::Real(number), Value::Integer));
    }
    if let Some(text) = value.as_string() {
        return Ok(Value::Text(text));
    }
    if let Some(buffer) = value.dyn_ref::<ArrayBuffer>() {
        return Ok(Value::Blob(Uint8Array::new(buffer).to_vec()));
    }
    if let Some(bytes) = value.dyn_ref::<Uint8Array>() {
        return Ok(Value::Blob(bytes.to_vec()));
    }
    if let Some(array) = value.dyn_ref::<Array>() {
        return array
            .iter()
            .map(|byte| {
                byte.as_f64()
                    .and_then(integer)
                    .and_then(|byte| u8::try_from(byte).ok())
                    .ok_or_else(|| failure(D1Error::Column))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Blob);
    }
    Err(failure(D1Error::Column))
}

#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "an integer within 2^53 of zero converts to a JS number exactly"
)]
fn number(value: i64) -> Result<f64, DatabaseError> {
    // NOTE: D1 binds only exact JS numbers, so a listing's open start i64::MAX/MIN binds as ±2^53.
    let value = match value {
        i64::MAX => EXACT,
        i64::MIN => -EXACT,
        value => value,
    };
    if (-EXACT..=EXACT).contains(&value) {
        Ok(value as f64)
    } else {
        Err(failure(D1Error::Integer(value)))
    }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a whole JS number within 2^53 of zero converts to an integer exactly"
)]
fn integer(number: f64) -> Option<i64> {
    (number.fract() == 0.0 && number.abs() <= EXACT_NUMBER).then_some(number as i64)
}

fn changes(result: &D1Result) -> Result<u64, DatabaseError> {
    result
        .meta()
        .map_err(|error| database_error(&error))?
        .and_then(|meta| meta.changes)
        .and_then(|changes| u64::try_from(changes).ok())
        .ok_or_else(|| failure(D1Error::Count))
}

fn database_error(error: &worker::Error) -> DatabaseError {
    let text = error.to_string();
    if let Some(constraint) = DatabaseError::from_sqlite_text(&text) {
        tracing::debug!(error = text, "a statement met a constraint");
        constraint
    } else {
        failure(D1Error::D1(text))
    }
}

fn failure(error: D1Error) -> DatabaseError {
    DatabaseError::Backend(BackendError::new(error))
}

#[cfg(test)]
mod tests;
