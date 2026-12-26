//! A SQLite facade that counts the statements SQLite compiles for reads (upstream `compileCounting` in chord
//! `test/sqlite/helpers.ts`, which counts the `SELECT`s its authorizer is asked about). A read statement counts when
//! it is first prepared and again whenever SQLite prepares it again (`SQLITE_STMTSTATUS_REPREPARE`): a bound
//! `LIMIT ?` does that at every run.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_durable::DurableResult;
use pi_durable::errors::DurableError;
use pi_durable::storage::sqlite::{SqliteDatabase, SqliteExecutor, SqliteRow, SqliteValue, TransactionCallback};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, StatementStatus, params_from_iter};

struct State {
    connection: Mutex<Connection>,
    prepared: Mutex<HashSet<String>>,
    compiles: AtomicU64,
}

/// An in-memory database counting read compiles; transaction handles count into the same total.
#[derive(Clone)]
pub struct CompileCounting(Arc<State>);

fn failed(error: rusqlite::Error) -> DurableError {
    DurableError::storage(format!("SQLite: {error}"))
}

fn to_sql(value: &SqliteValue) -> Value {
    match value {
        SqliteValue::Null => Value::Null,
        SqliteValue::Integer(value) => Value::Integer(*value),
        SqliteValue::Real(value) => Value::Real(*value),
        SqliteValue::Text(value) => Value::Text(value.clone()),
        SqliteValue::Blob(value) => Value::Blob(value.clone()),
    }
}

fn from_sql(value: ValueRef<'_>) -> SqliteValue {
    match value {
        ValueRef::Null => SqliteValue::Null,
        ValueRef::Integer(value) => SqliteValue::Integer(value),
        ValueRef::Real(value) => SqliteValue::Real(value),
        ValueRef::Text(text) => SqliteValue::Text(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => SqliteValue::Blob(bytes.to_vec()),
    }
}

impl CompileCounting {
    pub fn open() -> Self {
        let connection = Connection::open_in_memory().unwrap();
        // Every statement of a test stays prepared: an eviction would count as a compile.
        connection.set_prepared_statement_cache_capacity(1_024);
        let state =
            State { connection: Mutex::new(connection), prepared: Mutex::default(), compiles: AtomicU64::new(0) };
        Self(Arc::new(state))
    }

    /// The read statements compiled so far.
    pub fn compiles(&self) -> u64 {
        self.0.compiles.load(Ordering::SeqCst)
    }

    fn query(&self, sql: &str, params: &[SqliteValue]) -> DurableResult<Vec<SqliteRow>> {
        if self.0.prepared.lock().unwrap().insert(sql.to_owned()) {
            self.0.compiles.fetch_add(1, Ordering::SeqCst);
        }
        let connection = self.0.connection.lock().unwrap();
        let mut statement = connection.prepare_cached(sql).map_err(failed)?;
        let names: Vec<String> = statement.column_names().map(String::from).collect();
        let mut found = Vec::new();
        {
            let mut rows = statement.query(params_from_iter(params.iter().map(to_sql))).map_err(failed)?;
            while let Some(row) = rows.next().map_err(failed)? {
                let columns =
                    names.iter().enumerate().map(|(index, name)| Ok((name.clone(), from_sql(row.get_ref(index)?))));
                found.push(SqliteRow { columns: columns.collect::<rusqlite::Result<_>>().map_err(failed)? });
            }
        }
        let reprepared = statement.reset_status(StatementStatus::RePrepare);
        self.0.compiles.fetch_add(reprepared as u64, Ordering::SeqCst);
        Ok(found)
    }

    fn run_statement(&self, sql: &str, params: &[SqliteValue]) -> DurableResult<u64> {
        let connection = self.0.connection.lock().unwrap();
        let mut statement = connection.prepare_cached(sql).map_err(failed)?;
        statement.execute(params_from_iter(params.iter().map(to_sql))).map_err(failed)?;
        Ok(connection.changes())
    }

    fn exec_batch(&self, sql: &str) -> DurableResult<()> {
        self.0.connection.lock().unwrap().execute_batch(sql).map_err(failed)
    }
}

#[async_trait]
impl SqliteExecutor for CompileCounting {
    async fn exec(&self, sql: &str) -> DurableResult<()> {
        self.exec_batch(sql)
    }

    async fn run(&self, sql: &str, params: &[SqliteValue]) -> DurableResult<()> {
        self.run_statement(sql, params).map(drop)
    }

    async fn run_counted(&self, sql: &str, params: &[SqliteValue]) -> DurableResult<u64> {
        self.run_statement(sql, params)
    }

    async fn get(&self, sql: &str, params: &[SqliteValue]) -> DurableResult<Option<SqliteRow>> {
        self.query(sql, params).map(|rows| rows.into_iter().next())
    }

    async fn all(&self, sql: &str, params: &[SqliteValue]) -> DurableResult<Vec<SqliteRow>> {
        self.query(sql, params)
    }
}

#[async_trait]
impl SqliteDatabase for CompileCounting {
    async fn transaction<'a>(&'a self, callback: TransactionCallback<'a>) -> DurableResult<()> {
        self.exec_batch("BEGIN IMMEDIATE")?;
        match callback(Arc::new(self.clone())).await {
            Ok(()) => self.exec_batch("COMMIT"),
            Err(error) => {
                self.exec_batch("ROLLBACK")?;
                Err(error)
            }
        }
    }

    async fn close(&self) -> DurableResult<()> {
        self.0.connection.lock().unwrap().flush_prepared_statement_cache();
        Ok(())
    }
}
