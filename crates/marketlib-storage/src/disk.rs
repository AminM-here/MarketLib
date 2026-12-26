//! Parquet files for data, SQLite for the index of fetched ranges.
//!
//! Layout: `data/<provider>/<instrument>/<kind>/<partition start>.parquet`.
//! Meant for one process at a time.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use marketlib_core::{DataKind, Dataset, Event, RecordedQuery, Records, Result, Store, TimeRange, Timestamp};
use rusqlite::{params, Connection};

use crate::{
    columns::{self, failed},
    memory::empty,
    merge,
};

pub struct ParquetStore {
    root: PathBuf,
    index: Mutex<Connection>,
}

/// Escapes all but a safe set, also keeping names distinct on
/// case-insensitive file systems.
fn file_name(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn kind_name(kind: DataKind) -> Result<String> {
    match kind {
        DataKind::Trades => Ok("trades".into()),
        DataKind::Bars(res) => Ok(format!("bars-{}s", res.secs())),
        _ => Err(failed("unsupported data kind")),
    }
}

fn relative_dir(dataset: &Dataset) -> Result<PathBuf> {
    Ok([
        file_name(&dataset.provider.0),
        file_name(&dataset.instrument.0),
        kind_name(dataset.kind)?,
    ]
    .iter()
    .collect())
}

/// Time covered by one file, in nanoseconds: a day of trades or 10,000 bars.
fn partition_span(kind: DataKind) -> i64 {
    match kind {
        DataKind::Bars(res) => res.nanos().saturating_mul(10_000),
        _ => Timestamp::from_secs(86_400).0,
    }
}

fn partition_of(time: Timestamp, span: i64) -> i64 {
    time.0.saturating_sub(time.0.rem_euclid(span))
}

impl ParquetStore {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).map_err(failed)?;
        let index = Connection::open(root.join("index.sqlite")).map_err(failed)?;
        index
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS coverage (dataset TEXT, start INTEGER, stop INTEGER);
                            CREATE INDEX IF NOT EXISTS coverage_dataset ON coverage (dataset);
                            CREATE TABLE IF NOT EXISTS events
                                (id INTEGER PRIMARY KEY AUTOINCREMENT, provider TEXT, instrument TEXT,
                                 received INTEGER, event TEXT);
                            CREATE INDEX IF NOT EXISTS events_key ON events (provider, instrument, received);",
            )
            .map_err(failed)?;
        Ok(Self {
            root,
            index: Mutex::new(index),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts of the existing files that overlap `range`.
    fn partitions(&self, dir: &Path, span: i64, range: TimeRange) -> Result<BTreeSet<i64>> {
        if !dir.exists() {
            return Ok(BTreeSet::new());
        }
        let mut found = BTreeSet::new();
        for entry in fs::read_dir(dir).map_err(failed)? {
            let path = entry.map_err(failed)?.path();
            if path.extension().is_none_or(|e| e != "parquet") {
                continue;
            }
            let start = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<i64>().ok());
            if let Some(start) = start {
                if start < range.end.0 && start.saturating_add(span) > range.start.0 {
                    found.insert(start);
                }
            }
        }
        Ok(found)
    }

    /// Rewrites every file that has data in `range` or receives some.
    fn rewrite(&self, dataset: &Dataset, range: TimeRange, new: &Records) -> Result<()> {
        let dir = self.root.join("data").join(relative_dir(dataset)?);
        let span = partition_span(dataset.kind);
        let mut touched = self.partitions(&dir, span, range)?;
        let times: Vec<Timestamp> = match new {
            Records::Bars(v) => v.iter().map(|b| b.time).collect(),
            Records::Trades(v) => v.iter().map(|t| t.time).collect(),
            _ => return Err(failed("unsupported record type")),
        };
        touched.extend(
            times
                .into_iter()
                .filter(|t| range.contains(*t))
                .map(|t| partition_of(t, span)),
        );
        for start in touched {
            let path = dir.join(format!("{start}.parquet"));
            let mut records = if path.exists() {
                columns::load(&path, dataset.kind)?
            } else {
                empty(dataset.kind)
            };
            let end = start.saturating_add(span);
            let part = TimeRange {
                start: range.start.max(Timestamp(start)),
                end: range.end.min(Timestamp(end)),
            };
            merge::replace(&mut records, part, new)?;
            if records.is_empty() {
                if path.exists() {
                    fs::remove_file(&path).map_err(failed)?;
                }
            } else {
                fs::create_dir_all(&dir).map_err(failed)?;
                columns::save(&path, &records)?;
            }
        }
        Ok(())
    }

    fn ranges(index: &Connection, key: &str) -> Result<Vec<TimeRange>> {
        let mut query = index
            .prepare("SELECT start, stop FROM coverage WHERE dataset = ?1 ORDER BY start")
            .map_err(failed)?;
        let rows = query
            .query_map([key], |row| {
                Ok(TimeRange {
                    start: Timestamp(row.get(0)?),
                    end: Timestamp(row.get(1)?),
                })
            })
            .map_err(failed)?;
        rows.collect::<rusqlite::Result<_>>().map_err(failed)
    }

    fn update_ranges(
        index: &mut Connection,
        key: &str,
        change: impl FnOnce(&mut Vec<TimeRange>),
    ) -> Result<()> {
        let transaction = index.transaction().map_err(failed)?;
        let mut ranges = Self::ranges(&transaction, key)?;
        change(&mut ranges);
        transaction
            .execute("DELETE FROM coverage WHERE dataset = ?1", [key])
            .map_err(failed)?;
        for r in ranges {
            transaction
                .execute(
                    "INSERT INTO coverage VALUES (?1, ?2, ?3)",
                    params![key, r.start.0, r.end.0],
                )
                .map_err(failed)?;
        }
        transaction.commit().map_err(failed)
    }

    fn key(dataset: &Dataset) -> Result<String> {
        Ok(relative_dir(dataset)?.to_string_lossy().into_owned())
    }
}

impl Store for ParquetStore {
    fn coverage(&self, dataset: &Dataset) -> Result<Vec<TimeRange>> {
        Self::ranges(&self.lock(), &Self::key(dataset)?)
    }

    fn write(&self, dataset: &Dataset, range: TimeRange, records: &Records) -> Result<()> {
        let mut index = self.lock();
        // Data first: a crash in between only causes a refetch.
        self.rewrite(dataset, range, records)?;
        Self::update_ranges(&mut index, &Self::key(dataset)?, |r| merge::add(r, range))
    }

    fn read(&self, dataset: &Dataset, range: TimeRange) -> Result<Records> {
        let _guard = self.lock();
        let dir = self.root.join("data").join(relative_dir(dataset)?);
        let mut all = empty(dataset.kind);
        for start in self.partitions(&dir, partition_span(dataset.kind), range)? {
            let part = columns::load(&dir.join(format!("{start}.parquet")), dataset.kind)?;
            match (&mut all, part) {
                (Records::Bars(a), Records::Bars(b)) => a.extend(b),
                (Records::Trades(a), Records::Trades(b)) => a.extend(b),
                _ => return Err(failed("record type does not match the dataset")),
            }
        }
        all.normalize(range);
        Ok(all)
    }

    fn invalidate(&self, dataset: &Dataset, range: TimeRange) -> Result<()> {
        let mut index = self.lock();
        // Index first: a crash in between only causes a refetch.
        Self::update_ranges(&mut index, &Self::key(dataset)?, |r| merge::remove(r, range))?;
        self.rewrite(dataset, range, &empty(dataset.kind))
    }

    fn append_events(&self, events: &[Event], keep_from: Timestamp) -> Result<()> {
        let mut index = self.lock();
        let transaction = index.transaction().map_err(failed)?;
        let mut keys = BTreeSet::new();
        for e in events {
            let text = serde_json::to_string(e).map_err(failed)?;
            transaction
                .prepare_cached(
                    "INSERT INTO events (provider, instrument, received, event) VALUES (?1, ?2, ?3, ?4)",
                )
                .and_then(|mut q| q.execute(params![e.provider.0, e.instrument.0, e.received.0, text]))
                .map_err(failed)?;
            keys.insert((&e.provider.0, &e.instrument.0));
        }
        for (provider, instrument) in keys {
            transaction
                .execute(
                    "DELETE FROM events WHERE provider = ?1 AND instrument = ?2 AND received < ?3",
                    params![provider, instrument, keep_from.0],
                )
                .map_err(failed)?;
        }
        transaction.commit().map_err(failed)
    }

    fn read_events(&self, query: &RecordedQuery, after: u64, limit: usize) -> Result<Vec<(u64, Event)>> {
        let index = self.lock();
        let mut statement = index
            .prepare_cached(
                "SELECT id, event FROM events WHERE provider = ?1 AND instrument = ?2
                 AND received >= ?3 AND received < ?4 AND id > ?5 ORDER BY id LIMIT ?6",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(
                params![
                    query.provider.0,
                    query.instrument.0,
                    query.range.start.0,
                    query.range.end.0,
                    after as i64,
                    limit as i64
                ],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .map_err(failed)?;
        rows.map(|row| {
            let (id, text) = row.map_err(failed)?;
            Ok((id as u64, serde_json::from_str(&text).map_err(failed)?))
        })
        .collect()
    }
}
