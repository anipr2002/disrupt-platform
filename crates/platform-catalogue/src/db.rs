//! The catalogue's SQL, run on SQLite or PostgreSQL alike.
//!
//! Statements are written once, in the SQL both understand, with SQLite's numbered
//! placeholders (`?1`), which become PostgreSQL's (`$1`) on the way there. Values travel
//! as four kinds ([`Value`]): integers (every column holding one is `BIGINT` in
//! PostgreSQL, as wide as SQLite's), text, bytes and null. Where the two differ in what
//! they answer, the statement says what it wants: `NULLS FIRST` or `LAST` on any column
//! that may be null, and `RETURNING` rather than SQLite's last row ID.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use postgres::types::{IsNull, ToSql, Type, to_sql_checked};
use postgres::{NoTls, Statement};

use crate::CatalogueError;

/// A value as it travels to and from the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Null,
    Int(i64),
    Text(String),
    Bytes(Vec<u8>),
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&String> for Value {
    fn from(value: &String) -> Self {
        Self::Text(value.clone())
    }
}

impl From<&[u8]> for Value {
    fn from(value: &[u8]) -> Self {
        Self::Bytes(value.to_vec())
    }
}

impl From<Vec<u8>> for Value {
    fn from(value: Vec<u8>) -> Self {
        Self::Bytes(value)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

/// Values for a statement, from anything that becomes one.
macro_rules! values {
    ($($value:expr),* $(,)?) => {
        [$($crate::db::Value::from($value)),*]
    };
}
pub(crate) use values;

/// One row of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row(Vec<Value>);

impl Row {
    fn at(&self, column: usize) -> Result<&Value, CatalogueError> {
        self.0
            .get(column)
            .ok_or_else(|| CatalogueError::Database(format!("an answer has no column {column}")))
    }

    fn wrong(column: usize, wanted: &str, found: &Value) -> CatalogueError {
        CatalogueError::Database(format!("column {column} holds {found:?}, not {wanted}"))
    }

    pub(crate) fn int(&self, column: usize) -> Result<i64, CatalogueError> {
        match self.at(column)? {
            Value::Int(value) => Ok(*value),
            other => Err(Self::wrong(column, "an integer", other)),
        }
    }

    pub(crate) fn maybe_int(&self, column: usize) -> Result<Option<i64>, CatalogueError> {
        match self.at(column)? {
            Value::Null => Ok(None),
            _ => self.int(column).map(Some),
        }
    }

    pub(crate) fn text(&self, column: usize) -> Result<String, CatalogueError> {
        match self.at(column)? {
            Value::Text(value) => Ok(value.clone()),
            other => Err(Self::wrong(column, "text", other)),
        }
    }

    pub(crate) fn maybe_text(&self, column: usize) -> Result<Option<String>, CatalogueError> {
        match self.at(column)? {
            Value::Null => Ok(None),
            _ => self.text(column).map(Some),
        }
    }

    pub(crate) fn bytes(&self, column: usize) -> Result<Vec<u8>, CatalogueError> {
        match self.at(column)? {
            Value::Bytes(value) => Ok(value.clone()),
            other => Err(Self::wrong(column, "bytes", other)),
        }
    }
}

/// What runs statements: the database itself, or a transaction under way on it.
pub(crate) trait Sql {
    /// Runs a statement, answering how many rows it changed.
    fn run(&self, sql: &str, values: &[Value]) -> Result<u64, CatalogueError>;
    /// Runs a query, answering its rows.
    fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>, CatalogueError>;
    /// The first row of a query's answer, if it has one.
    fn row(&self, sql: &str, values: &[Value]) -> Result<Option<Row>, CatalogueError> {
        Ok(self.rows(sql, values)?.into_iter().next())
    }
}

impl From<rusqlite::Error> for CatalogueError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<postgres::Error> for CatalogueError {
    fn from(error: postgres::Error) -> Self {
        // A trigger's or constraint's own words say more than "db error".
        let said = error
            .as_db_error()
            .map_or_else(|| error.to_string(), |db| db.message().to_owned());
        Self::Database(said)
    }
}

impl rusqlite::ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        use rusqlite::types::{ToSqlOutput, ValueRef};
        Ok(ToSqlOutput::Borrowed(match self {
            Self::Null => ValueRef::Null,
            Self::Int(value) => ValueRef::Integer(*value),
            Self::Text(value) => ValueRef::Text(value.as_bytes()),
            Self::Bytes(value) => ValueRef::Blob(value),
        }))
    }
}

fn sqlite_row(row: &rusqlite::Row<'_>, columns: usize) -> rusqlite::Result<Row> {
    use rusqlite::types::ValueRef;
    let mut values = Vec::with_capacity(columns);
    for column in 0..columns {
        values.push(match row.get_ref(column)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(value) => Value::Int(value),
            ValueRef::Real(value) => Value::Text(value.to_string()),
            ValueRef::Text(value) => Value::Text(String::from_utf8_lossy(value).into_owned()),
            ValueRef::Blob(value) => Value::Bytes(value.to_vec()),
        });
    }
    Ok(Row(values))
}

impl Sql for rusqlite::Connection {
    fn run(&self, sql: &str, values: &[Value]) -> Result<u64, CatalogueError> {
        let changed = self
            .prepare_cached(sql)?
            .execute(rusqlite::params_from_iter(values))?;
        Ok(u64::try_from(changed).unwrap_or(u64::MAX))
    }

    fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>, CatalogueError> {
        let mut statement = self.prepare_cached(sql)?;
        let columns = statement.column_count();
        let rows = statement.query_map(rusqlite::params_from_iter(values), |row| {
            sqlite_row(row, columns)
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

impl ToSql for Value {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut postgres::types::private::BytesMut,
    ) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        match self {
            Self::Null => Ok(IsNull::Yes),
            Self::Int(value) => match *ty {
                Type::INT4 => i32::try_from(*value)?.to_sql(ty, out),
                Type::INT2 => i16::try_from(*value)?.to_sql(ty, out),
                _ => value.to_sql(ty, out),
            },
            Self::Text(value) => value.to_sql(ty, out),
            Self::Bytes(value) => value.to_sql(ty, out),
        }
    }

    fn accepts(_: &Type) -> bool {
        // Checked as each value is written, against the type the statement wants.
        true
    }

    to_sql_checked!();
}

fn postgres_row(row: &postgres::Row) -> Result<Row, CatalogueError> {
    let mut values = Vec::with_capacity(row.len());
    for (at, column) in row.columns().iter().enumerate() {
        let ty = column.type_();
        values.push(if *ty == Type::INT8 {
            row.try_get::<_, Option<i64>>(at)?
                .map_or(Value::Null, Value::Int)
        } else if *ty == Type::INT4 {
            row.try_get::<_, Option<i32>>(at)?
                .map_or(Value::Null, |v| Value::Int(i64::from(v)))
        } else if *ty == Type::INT2 {
            row.try_get::<_, Option<i16>>(at)?
                .map_or(Value::Null, |v| Value::Int(i64::from(v)))
        } else if *ty == Type::BOOL {
            row.try_get::<_, Option<bool>>(at)?
                .map_or(Value::Null, |v| Value::Int(i64::from(v)))
        } else if *ty == Type::BYTEA {
            row.try_get::<_, Option<Vec<u8>>>(at)?
                .map_or(Value::Null, Value::Bytes)
        } else {
            row.try_get::<_, Option<String>>(at)?
                .map_or(Value::Null, Value::Text)
        });
    }
    Ok(Row(values))
}

/// `sql` with SQLite's numbered placeholders (`?1`) as PostgreSQL's (`$1`); text in
/// quotes is left as it is.
pub(crate) fn to_postgres(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut quoted = false;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            quoted = !quoted;
        }
        if c == '?' && !quoted && chars.peek().is_some_and(char::is_ascii_digit) {
            out.push('$');
        } else {
            out.push(c);
        }
    }
    out
}

/// A PostgreSQL connection with the statements it has prepared, kept for as long as it
/// is open: adding a recording runs one statement for each of thousands of chunks.
pub(crate) struct Postgres {
    client: postgres::Client,
    prepared: HashMap<String, Statement>,
}

impl std::fmt::Debug for Postgres {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Postgres")
            .field("prepared", &self.prepared.len())
            .finish_non_exhaustive()
    }
}

impl Postgres {
    /// The connection itself, for making tables.
    pub(crate) fn client(&mut self) -> &mut postgres::Client {
        &mut self.client
    }
}

fn prepared<C: postgres::GenericClient>(
    client: &mut C,
    kept: &mut HashMap<String, Statement>,
    sql: &str,
) -> Result<Statement, CatalogueError> {
    if let Some(statement) = kept.get(sql) {
        return Ok(statement.clone());
    }
    let statement = client.prepare(&to_postgres(sql))?;
    kept.insert(sql.to_owned(), statement.clone());
    Ok(statement)
}

fn as_params(values: &[Value]) -> Vec<&(dyn ToSql + Sync)> {
    values.iter().map(|v| v as &(dyn ToSql + Sync)).collect()
}

/// A transaction under way on PostgreSQL.
struct PostgresTransaction<'a> {
    tx: RefCell<postgres::Transaction<'a>>,
    prepared: RefCell<&'a mut HashMap<String, Statement>>,
}

impl Sql for PostgresTransaction<'_> {
    fn run(&self, sql: &str, values: &[Value]) -> Result<u64, CatalogueError> {
        let mut tx = self.tx.borrow_mut();
        let statement = prepared(&mut *tx, &mut self.prepared.borrow_mut(), sql)?;
        Ok(tx.execute(&statement, &as_params(values))?)
    }

    fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>, CatalogueError> {
        let mut tx = self.tx.borrow_mut();
        let statement = prepared(&mut *tx, &mut self.prepared.borrow_mut(), sql)?;
        tx.query(&statement, &as_params(values))?
            .iter()
            .map(postgres_row)
            .collect()
    }
}

/// The database the catalogue is kept in.
#[derive(Debug)]
pub(crate) enum Db {
    Sqlite(rusqlite::Connection),
    /// One connection, as SQLite has: the server asks the catalogue one thing at a time.
    Postgres(Box<Mutex<Postgres>>),
}

impl Db {
    /// Connects to the PostgreSQL at `url`, such as `postgres://user:password@host/db`.
    pub(crate) fn postgres(url: &str) -> Result<Self, CatalogueError> {
        let client = postgres::Client::connect(url, NoTls)?;
        Ok(Self::Postgres(Box::new(Mutex::new(Postgres {
            client,
            prepared: HashMap::new(),
        }))))
    }

    /// Runs `work` in one transaction: all it does is kept, or, if it fails, none.
    pub(crate) fn transaction<T>(
        &self,
        work: impl FnOnce(&dyn Sql) -> Result<T, CatalogueError>,
    ) -> Result<T, CatalogueError> {
        match self {
            Self::Sqlite(db) => {
                let tx = db.unchecked_transaction()?;
                let done = work(&*tx)?;
                tx.commit()?;
                Ok(done)
            }
            Self::Postgres(db) => {
                let mut db = db.lock().unwrap_or_else(PoisonError::into_inner);
                let Postgres { client, prepared } = &mut *db;
                let tx = PostgresTransaction {
                    tx: RefCell::new(client.transaction()?),
                    prepared: RefCell::new(prepared),
                };
                let done = work(&tx)?;
                tx.tx.into_inner().commit()?;
                Ok(done)
            }
        }
    }
}

impl Sql for Db {
    fn run(&self, sql: &str, values: &[Value]) -> Result<u64, CatalogueError> {
        match self {
            Self::Sqlite(db) => db.run(sql, values),
            Self::Postgres(db) => {
                let mut db = db.lock().unwrap_or_else(PoisonError::into_inner);
                let Postgres {
                    client,
                    prepared: kept,
                } = &mut *db;
                let statement = prepared(client, kept, sql)?;
                Ok(client.execute(&statement, &as_params(values))?)
            }
        }
    }

    fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>, CatalogueError> {
        match self {
            Self::Sqlite(db) => db.rows(sql, values),
            Self::Postgres(db) => {
                let mut db = db.lock().unwrap_or_else(PoisonError::into_inner);
                let Postgres {
                    client,
                    prepared: kept,
                } = &mut *db;
                let statement = prepared(client, kept, sql)?;
                client
                    .query(&statement, &as_params(values))?
                    .iter()
                    .map(postgres_row)
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn placeholders_should_be_numbered_as_postgresql_numbers_them() {
        assert_eq!(
            to_postgres("SELECT a FROM t WHERE b = ?1 AND c = ?12"),
            "SELECT a FROM t WHERE b = $1 AND c = $12"
        );
    }

    #[test]
    fn a_question_mark_in_quotes_should_be_left_as_it_is() {
        assert_eq!(
            to_postgres("SELECT '?1', ?2 WHERE x = 'a''?3'"),
            "SELECT '?1', $2 WHERE x = 'a''?3'"
        );
    }

    #[test]
    fn values_should_come_back_from_sqlite_as_they_went() {
        let db = rusqlite::Connection::open_in_memory().unwrap();

        let row = db
            .row(
                "SELECT ?1, ?2, ?3, ?4",
                &values![7_i64, "seven", vec![7_u8], None::<String>],
            )
            .unwrap()
            .unwrap();

        assert_eq!(row.int(0).unwrap(), 7);
        assert_eq!(row.text(1).unwrap(), "seven");
        assert_eq!(row.bytes(2).unwrap(), [7]);
        assert_eq!(row.maybe_text(3).unwrap(), None);
        assert!(row.text(0).is_err());
    }

    #[test]
    fn a_transaction_that_fails_should_keep_nothing() {
        let db = Db::Sqlite(rusqlite::Connection::open_in_memory().unwrap());
        db.run("CREATE TABLE t (x INTEGER)", &[]).unwrap();

        let failed = db.transaction(|tx| {
            tx.run("INSERT INTO t (x) VALUES (1)", &[])?;
            Err::<(), _>(CatalogueError::Invalid("no".into()))
        });

        assert!(failed.is_err());
        assert_eq!(db.rows("SELECT x FROM t", &[]).unwrap().len(), 0);
    }
}
