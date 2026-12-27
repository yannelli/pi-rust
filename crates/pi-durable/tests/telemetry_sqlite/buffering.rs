//! Port of upstream `describe("SQLite telemetry buffering and aggregation")`: queueing, aggregation, capacity,
//! the one-second flush, retention, and close. Failure cases are in `failures.rs`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use pi_durable::storage::sqlite::SqliteDatabase;
use pi_durable::telemetry_sqlite::{SqliteTelemetryOptions, create_sqlite_telemetry};
use pi_telemetry::{
    HistogramOptions, InstrumentOptions, SpanAttributes, SpanOptions, TelemetryContextExt, TelemetryMetrics,
    TelemetrySpan, TelemetryStore, TraceQuery,
};
use serde_json::{Value, json};

use super::support::{Fixture, Spy, set, stopped_clock};

type Slot = Arc<Mutex<Option<Arc<dyn TelemetrySpan>>>>;

/// Every key of `expected` has the same value in `row`, like `toMatchObject`.
pub fn assert_subset(row: &Value, expected: Value) {
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(&row[key], value, "{key} of {row}");
    }
}

fn add(f: &Fixture, name: &str, value: f64) {
    f.telemetry.counter(name, InstrumentOptions::default()).add(value, SpanAttributes::new());
}

async fn root(f: &Fixture, name: &str) {
    f.telemetry.start_infallible_span(SpanOptions::new(name), |_| async {}).await;
}

#[tokio::test(start_paused = true)]
async fn orders_spans_started_in_the_same_millisecond_as_they_started_a_traces_first_span_siblings() {
    // Both clocks stopped: every span starts at the same microsecond, so only the start sequence orders them.
    let clock = stopped_clock(20_001.0, 500.0).0;
    let f = Fixture::new(SqliteTelemetryOptions { clock: Some(clock), ..Default::default() }).await;
    f.telemetry
        .start_infallible_span(SpanOptions::new("root"), |span| async move {
            for index in 0..11 {
                span.start_infallible_span(SpanOptions::new(format!("child {index}")), |_| async {}).await;
            }
        })
        .await;
    f.flush().await;
    let query = TraceQuery { name: Some("root".into()), ..TraceQuery::default() };
    let traces = f.telemetry.find_traces(query).await.unwrap().traces;
    let names: Vec<&str> = traces[0].spans.iter().map(|span| span.name.as_str()).collect();
    let expected: Vec<String> =
        std::iter::once("root".into()).chain((0..11).map(|index| format!("child {index}"))).collect();
    assert_eq!(names, expected);
}

#[tokio::test(start_paused = true)]
async fn stores_span_times_in_whole_microseconds_read_back_as_milliseconds() {
    let (clock, wall, monotonic) = stopped_clock(20_001.0, 500.0);
    let f = Fixture::new(SqliteTelemetryOptions { clock: Some(clock), ..Default::default() }).await;
    // The wall clock moves with the monotonic one, at microsecond resolution, as upstream's `telemetryNow` does.
    let at = move |wall_ms: f64, monotonic_ms: f64| {
        set(&wall, wall_ms);
        set(&monotonic, monotonic_ms);
    };
    f.telemetry
        .start_infallible_span(SpanOptions::new("root"), |span| async move {
            at(20_001.125, 500.125);
            let parent = span.clone();
            span.start_infallible_span(SpanOptions::new("child"), |_| async move {
                at(20_001.5, 500.5);
                parent.add_event("half", SpanAttributes::new());
            })
            .await;
        })
        .await;
    f.flush().await;
    let rows = f.db.rows("SELECT name, started_us, ended_us, events FROM telemetry_spans ORDER BY started_us").await;
    assert_eq!(
        rows,
        json!([
            {
                "name": "root",
                "started_us": 20_001_000,
                "ended_us": 20_001_500,
                "events": r#"[{"name":"half","time_ms":0.5,"attributes":{}}]"#,
            },
            { "name": "child", "started_us": 20_001_125, "ended_us": 20_001_500, "events": "[]" },
        ])
    );
    let query = TraceQuery { start_min: Some(20_001.0), start_max: Some(20_001.0), ..TraceQuery::default() };
    let traces = f.telemetry.find_traces(query).await.unwrap().traces;
    let times: Vec<(f64, f64)> = traces[0].spans.iter().map(|span| (span.started_ms, span.ended_ms)).collect();
    assert_eq!(times, [(20_001.0, 20_001.5), (20_001.125, 20_001.5)]);
}

#[tokio::test(start_paused = true)]
async fn migrates_a_store_of_version_1_milliseconds_to_microseconds_its_rows_kept() {
    let db = Spy::open().await;
    // Version 1 as it shipped: its tables and one span.
    db.exec(
        "CREATE TABLE telemetry_schema (singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
\t\t\t\tversion INTEGER NOT NULL CHECK (version >= 0)) STRICT",
    )
    .await;
    db.run("INSERT INTO telemetry_schema VALUES (1, 1)", &[]).await;
    db.exec(
        "CREATE TABLE telemetry_spans (id TEXT PRIMARY KEY, trace_id TEXT NOT NULL, parent_id TEXT,
\t\t\t\tname TEXT, started_ms REAL, ended_ms REAL NOT NULL, attributes TEXT, events TEXT, links TEXT, status TEXT)",
    )
    .await;
    db.exec("CREATE INDEX telemetry_spans_started_ms ON telemetry_spans(started_ms)").await;
    db.exec(
        "CREATE TABLE telemetry_metrics (interval_ms INTEGER, series_key TEXT, name TEXT, kind TEXT,
\t\t\t\tunit TEXT, attributes TEXT, count INTEGER, sum REAL, min REAL, max REAL, PRIMARY KEY(interval_ms, series_key))",
    )
    .await;
    db.run(
        r#"INSERT INTO telemetry_spans VALUES ('old:1', 'old:1', NULL, 'old', 1000, 1002.5, '{}', '[]', '[]', '{"status":"ok"}')"#,
        &[],
    )
    .await;
    let telemetry = create_sqlite_telemetry(db.clone(), SqliteTelemetryOptions::default()).await.unwrap();
    assert_eq!(db.rows("SELECT version FROM telemetry_schema").await, json!([{ "version": 2 }]));
    let rows = db.rows("SELECT started_us, ended_us FROM telemetry_spans").await;
    assert_eq!(rows, json!([{ "started_us": 1_000_000, "ended_us": 1_002_500 }]));
    let trace = telemetry.get_trace("old:1").await.unwrap().unwrap();
    let times: Vec<(f64, f64)> = trace.spans.iter().map(|span| (span.started_ms, span.ended_ms)).collect();
    assert_eq!(times, [(1000.0, 1002.5)]);
    telemetry.close().await.unwrap();
    db.close().await.unwrap();
}

#[tokio::test]
async fn span_id_scopes_are_uuidv7_in_creation_order() {
    let mut scopes = Vec::new();
    for _ in 0..3 {
        let f = Fixture::new(Default::default()).await;
        root(&f, "root").await;
        f.flush().await;
        let rows = f.db.rows("SELECT id FROM telemetry_spans").await;
        let id = rows[0]["id"].as_str().unwrap().to_owned();
        let (scope, _) = id.split_once(':').unwrap();
        assert_eq!((scope.len(), &scope[14..15]), (36, "7"), "{scope}");
        scopes.push(scope.to_owned());
    }
    assert!(scopes.windows(2).all(|pair| pair[0] < pair[1]), "{scopes:?}");
}

#[tokio::test(start_paused = true)]
async fn does_not_execute_sql_while_recording_and_stores_only_settled_spans() {
    let f = Fixture::new(Default::default()).await;
    let (release, gate) = futures::channel::oneshot::channel::<()>();
    let (slot, metrics): (Slot, _) = (Slot::default(), f.telemetry.clone());
    let active = slot.clone();
    let pending = f.telemetry.start_infallible_span(SpanOptions::new("active"), move |span| {
        span.add_event("begin", SpanAttributes::new());
        metrics.counter("calls", InstrumentOptions::default()).add(1.0, SpanAttributes::new());
        *active.lock().unwrap() = Some(span);
        async move {
            let _ = gate.await;
        }
    });
    assert_eq!(f.db.count(), 0);
    f.flush().await;
    assert_eq!(f.db.rows("SELECT * FROM telemetry_spans").await, json!([]));
    release.send(()).unwrap();
    pending.await;
    assert_eq!(f.db.count(), 1);
    let span = slot.lock().unwrap().clone().unwrap();
    span.add_event("late", SpanAttributes::new());
    f.flush().await;
    let row = f.db.rows("SELECT * FROM telemetry_spans").await[0].clone();
    assert!(row["ended_us"].as_i64().unwrap() >= row["started_us"].as_i64().unwrap());
    let events: Value = serde_json::from_str(row["events"].as_str().unwrap()).unwrap();
    assert_eq!(events.as_array().unwrap().len(), 1);
    assert_subset(&events[0], json!({ "name": "begin", "attributes": {} }));
    assert!(events[0]["time_ms"].is_number());
}

#[tokio::test(start_paused = true)]
async fn aggregates_canonical_series_by_interval_and_writes_partial_intervals_only_on_close() {
    let f = Fixture::at(20_001.0, Default::default()).await;
    let options = HistogramOptions { unit: Some("ms".into()), boundaries: Some(vec![1.0, 10.0]), ..Default::default() };
    let metric = f.telemetry.histogram("duration", options);
    metric.record(2.0, SpanAttributes::new().with("b", vec!["original"]).with("a", true), None);
    metric.record(8.0, SpanAttributes::new().with("a", true).with("b", vec!["original"]), None);
    f.telemetry.up_down_counter("active", InstrumentOptions::default()).add(-1.0, SpanAttributes::new());
    f.flush().await;
    assert_eq!(f.db.rows("SELECT * FROM telemetry_metrics").await, json!([]));
    f.set_now(30_001.0);
    metric.record(4.0, SpanAttributes::new().with("b", vec!["original"]).with("a", true), None);
    f.flush().await;
    let rows = f.db.rows("SELECT * FROM telemetry_metrics ORDER BY name").await;
    assert_eq!(rows.as_array().unwrap().len(), 2);
    let active =
        json!({ "name": "active", "kind": "upDownCounter", "unit": null, "count": 1, "sum": -1, "min": -1, "max": -1 });
    assert_subset(&rows[0], active);
    let duration = json!({
        "interval_ms": 20_000, "name": "duration", "kind": "histogram", "unit": "ms",
        "attributes": r#"{"a":true,"b":["original"]}"#, "count": 2, "sum": 10, "min": 2, "max": 8,
        "series_key": r#"["duration","histogram","ms","{\"a\":true,\"b\":[\"original\"]}"]"#,
    });
    assert_subset(&rows[1], duration);
    f.telemetry.close().await.unwrap();
    let partial = f.db.rows("SELECT count, sum FROM telemetry_metrics WHERE interval_ms = 30000").await;
    assert_eq!(partial, json!([{ "count": 1, "sum": 4 }]));
}

#[tokio::test(start_paused = true)]
async fn separates_kind_name_unit_and_caller_attributes_without_retaining_descriptions_or_boundaries() {
    let f = Fixture::new(Default::default()).await;
    let metrics = &f.telemetry;
    metrics.counter("same", InstrumentOptions::default()).add(1.0, SpanAttributes::new());
    metrics
        .counter("same", InstrumentOptions { unit: Some("By".into()), ..Default::default() })
        .add(2.0, Default::default());
    metrics.up_down_counter("same", InstrumentOptions::default()).add(3.0, SpanAttributes::new());
    metrics.counter("other", InstrumentOptions::default()).add(4.0, SpanAttributes::new());
    metrics.counter("same", InstrumentOptions::default()).add(5.0, SpanAttributes::new().with("method", "read"));
    let histogram = |description: &str, boundary: f64| HistogramOptions {
        description: Some(description.into()),
        boundaries: Some(vec![boundary]),
        ..Default::default()
    };
    metrics.histogram("same", histogram("first", 1.0)).record(6.0, SpanAttributes::new(), None);
    metrics.histogram("same", histogram("second", 2.0)).record(7.0, SpanAttributes::new(), None);
    f.telemetry.close().await.unwrap();
    let rows = f.db.rows("SELECT * FROM telemetry_metrics").await;
    assert_eq!(rows.as_array().unwrap().len(), 6);
    let histogram = rows.as_array().unwrap().iter().find(|row| row["kind"] == "histogram").unwrap();
    assert_subset(histogram, json!({ "count": 2, "sum": 13, "min": 6, "max": 7 }));
}

#[tokio::test(start_paused = true)]
async fn strictly_bounds_queued_spans_including_the_in_flight_batch_and_bounds_pending_metric_series() {
    let f = Fixture::new(SqliteTelemetryOptions { max_queued_spans: Some(1), ..Default::default() }).await;
    root(&f, "first").await;
    add(&f, "first", 1.0);
    add(&f, "first", 2.0);
    add(&f, "overflow", 3.0);
    let (entered, release) = f.db.hold();
    let flushing = f.telemetry.flush();
    entered.notified().await;
    root(&f, "overflow").await;
    assert_eq!((f.telemetry.dropped_spans(), f.telemetry.dropped_measurements()), (1, 1));
    release.send(true).unwrap();
    flushing.await.unwrap();
    root(&f, "after").await;
    f.telemetry.close().await.unwrap();
    let names = f.db.rows("SELECT name FROM telemetry_spans ORDER BY rowid").await;
    assert_eq!(names, json!([{ "name": "first" }, { "name": "after" }]));
    let metrics = f.db.rows("SELECT name, count, sum FROM telemetry_metrics").await;
    assert_eq!(metrics, json!([{ "name": "first", "count": 2, "sum": 3 }]));
}

#[tokio::test(start_paused = true)]
async fn counts_in_flight_metric_intervals_against_capacity_until_commit() {
    let f = Fixture::at(20_001.0, SqliteTelemetryOptions { max_queued_spans: Some(1), ..Default::default() }).await;
    add(&f, "calls", 1.0);
    f.set_now(30_001.0);
    let (entered, release) = f.db.hold();
    let flushing = f.telemetry.flush();
    entered.notified().await;
    add(&f, "calls", 2.0);
    assert_eq!(f.telemetry.dropped_measurements(), 1);
    release.send(true).unwrap();
    flushing.await.unwrap();
    add(&f, "calls", 3.0);
    f.telemetry.close().await.unwrap();
    let rows = f.db.rows("SELECT interval_ms, sum FROM telemetry_metrics ORDER BY interval_ms").await;
    assert_eq!(rows, json!([{ "interval_ms": 20_000, "sum": 1 }, { "interval_ms": 30_000, "sum": 3 }]));
}

#[tokio::test(start_paused = true)]
async fn flushes_once_per_second_and_retains_only_rows_inside_the_retention_window() {
    let f = Fixture::at(20_001.0, SqliteTelemetryOptions { retention_ms: Some(20_000.0), ..Default::default() }).await;
    root(&f, "old").await;
    add(&f, "old", 1.0);
    tokio::time::sleep(Duration::from_millis(1001)).await;
    assert_eq!(f.db.rows("SELECT name FROM telemetry_spans").await, json!([{ "name": "old" }]));
    f.set_now(50_001.0);
    root(&f, "recent").await;
    add(&f, "recent", 1.0);
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(f.db.rows("SELECT name FROM telemetry_spans").await, json!([{ "name": "recent" }]));
    assert_eq!(f.db.rows("SELECT name FROM telemetry_metrics").await, json!([]));
    f.telemetry.close().await.unwrap();
    assert_eq!(f.db.rows("SELECT name FROM telemetry_metrics").await, json!([{ "name": "recent" }]));
}

#[tokio::test(start_paused = true)]
async fn serializes_concurrent_flush_and_close_without_losing_measurements_recorded_during_writes() {
    let f = Fixture::at(20_001.0, Default::default()).await;
    add(&f, "calls", 1.0);
    f.set_now(30_001.0);
    let (entered, release) = f.db.hold();
    let first = f.telemetry.flush();
    entered.notified().await;
    add(&f, "calls", 2.0);
    let second = f.telemetry.flush();
    let close = f.telemetry.close();
    assert!(close.ptr_eq(&f.telemetry.close()));
    release.send(true).unwrap();
    let (first, second, close) = tokio::join!(first, second, close);
    first.and(second).and(close).unwrap();
    assert_eq!(f.db.maximum.load(std::sync::atomic::Ordering::SeqCst), 1);
    let rows = f.db.rows("SELECT interval_ms, sum FROM telemetry_metrics ORDER BY interval_ms").await;
    assert_eq!(rows, json!([{ "interval_ms": 20_000, "sum": 1 }, { "interval_ms": 30_000, "sum": 2 }]));
}

#[tokio::test(start_paused = true)]
async fn close_does_not_wait_for_active_callbacks_ignores_late_completions_and_leaves_the_database_open() {
    let f = Fixture::new(Default::default()).await;
    let (release, gate) = futures::channel::oneshot::channel::<()>();
    let slot = Slot::default();
    let active = slot.clone();
    let pending = f.telemetry.start_infallible_span(SpanOptions::new("active"), move |span| {
        *active.lock().unwrap() = Some(span);
        async move {
            let _ = gate.await;
        }
    });
    root(&f, "settled").await;
    f.telemetry.close().await.unwrap();
    assert_eq!(f.db.rows("SELECT name FROM telemetry_spans").await, json!([{ "name": "settled" }]));
    let span = slot.lock().unwrap().clone().unwrap();
    span.add_event("late", SpanAttributes::new());
    span.start_infallible_span(SpanOptions::new("late-child"), |_| async {}).await;
    add(&f, "late", 1.0);
    release.send(()).unwrap();
    pending.await;
    f.flush().await;
    assert_eq!(f.db.rows("SELECT name FROM telemetry_spans").await, json!([{ "name": "settled" }]));
    assert_eq!(f.db.rows("SELECT * FROM telemetry_metrics").await, json!([]));
}
