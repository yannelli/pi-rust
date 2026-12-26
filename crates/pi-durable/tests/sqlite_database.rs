//! Port of upstream chord `test/sqlite/database.test.ts`: a bound limit (`BOUND_LIMIT`) limits the rows as `LIMIT ?`
//! does, and SQLite compiles its statement once, where a bare `LIMIT ?` compiles at every run.

use pi_durable::storage::sqlite::{
    BOUND_LIMIT, BundledSqliteDatabase, SqliteDatabase, SqliteStorageOptions, SqliteValue,
};

use crate::support::sqlite_compiles::CompileCounting;

const SELECT_BARE: &str = "SELECT n FROM numbers WHERE n >= ? ORDER BY n LIMIT ?";

fn select_bound() -> String {
    format!("SELECT n FROM numbers WHERE n >= ? ORDER BY n {BOUND_LIMIT}")
}

/// `db` with a table of the numbers 0 to 9.
async fn numbers(db: &dyn SqliteDatabase) {
    db.exec("CREATE TABLE numbers (n INTEGER PRIMARY KEY)").await.unwrap();
    for n in 0..10 {
        db.run("INSERT INTO numbers VALUES (?)", &[SqliteValue::Integer(n)]).await.unwrap();
    }
}

async fn rows(db: &dyn SqliteDatabase, sql: &str, from: i64, limit: i64) -> Vec<i64> {
    let rows = db.all(sql, &[SqliteValue::Integer(from), SqliteValue::Integer(limit)]).await.unwrap();
    rows.iter().map(|row| row.integer("n").unwrap()).collect()
}

#[tokio::test]
async fn limits_the_rows_as_limit_does_minus_one_for_all() {
    let db = BundledSqliteDatabase::open(":memory:", SqliteStorageOptions::default()).await.unwrap();
    numbers(&db).await;
    let bound = select_bound();
    assert_eq!(rows(&db, &bound, 4, 2).await, [4, 5]);
    assert_eq!(rows(&db, &bound, 4, -1).await, [4, 5, 6, 7, 8, 9]);
    assert_eq!(rows(&db, &bound, 4, 0).await, rows(&db, SELECT_BARE, 4, 0).await);
    db.close().await.unwrap();
}

// SQLite's planner reads a bare `LIMIT ?`'s value, so each bind expires the statement and the next run compiles it
// again. If a SQLite version stops doing either, this says so.
#[tokio::test]
async fn is_compiled_once_whatever_the_limit_a_bare_limit_compiles_at_every_run() {
    let db = CompileCounting::open();
    numbers(&db).await;
    let runs = async |sql: &str| {
        rows(&db, sql, 0, 1).await;
        let before = db.compiles();
        for limit in [1, 1, 5, -1] {
            rows(&db, sql, 0, limit).await;
        }
        db.compiles() - before
    };
    assert_eq!(runs(&select_bound()).await, 0);
    assert_eq!(runs(SELECT_BARE).await, 4);
    db.close().await.unwrap();
}
