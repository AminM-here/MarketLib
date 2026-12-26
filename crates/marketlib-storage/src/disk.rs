//! Parquet files for data, SQLite for the index of fetched ranges.
//!
//! Layout: `data/<provider>/<instrument>/<kind>/<partition>.<seq>.<first>.<last>.parquet`.
//! A partition is split into parts with separate time ranges, so new data is
//! written without rewriting old data. A lock file keeps other processes out.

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
    /// Held for the life of the store.
    _lock: fs::File,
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
        file_name(dataset.instrument.as_str()),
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

/// One data file and the times of its first and last record.
struct Part {
    path: PathBuf,
    partition: i64,
    /// A higher number replaces overlapping parts left behind by a crash.
    seq: u64,
    first: i64,
    last: i64,
}

impl Part {
    fn parse(path: PathBuf, span: i64) -> Option<Self> {
        if path.extension()? != "parquet" {
            return None;
        }
        let fields: Vec<&str> = path.file_stem()?.to_str()?.split('.').collect();
        let partition: i64 = fields.first()?.parse().ok()?;
        let (seq, first, last) = match fields.as_slice() {
            // Written by an earlier version: one file per partition.
            [_] => (0, partition, partition.saturating_add(span - 1)),
            [_, seq, first, last] => (seq.parse().ok()?, first.parse().ok()?, last.parse().ok()?),
            _ => return None,
        };
        Some(Self {
            path,
            partition,
            seq,
            first,
            last,
        })
    }

    fn overlaps(&self, range: TimeRange) -> bool {
        self.first < range.end.0 && self.last >= range.start.0
    }

    fn size(&self) -> Result<u64> {
        Ok(fs::metadata(&self.path).map_err(failed)?.len())
    }
}

/// The live parts in time order. Removes any superseded by a newer one.
fn list(dir: &Path, span: i64) -> Result<Vec<Part>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).map_err(failed)? {
        found.extend(Part::parse(entry.map_err(failed)?.path(), span));
    }
    found.sort_by_key(|p| (p.partition, std::cmp::Reverse(p.seq)));
    let mut live: Vec<Part> = Vec::new();
    for part in found {
        let superseded = live
            .iter()
            .rev()
            .take_while(|p| p.partition == part.partition)
            .any(|p| p.first <= part.last && part.first <= p.last);
        if superseded {
            fs::remove_file(&part.path).map_err(failed)?;
        } else {
            live.push(part);
        }
    }
    live.sort_by_key(|p| (p.partition, p.first));
    Ok(live)
}

fn times(records: &Records) -> Result<Vec<Timestamp>> {
    match records {
        Records::Bars(v) => Ok(v.iter().map(|b| b.time).collect()),
        Records::Trades(v) => Ok(v.iter().map(|t| t.time).collect()),
        _ => Err(failed("unsupported record type")),
    }
}

fn load_all(parts: &[Part], kind: DataKind) -> Result<Records> {
    let mut all = empty(kind);
    for part in parts {
        match (&mut all, columns::load(&part.path, kind)?) {
            (Records::Bars(a), Records::Bars(b)) => a.extend(b),
            (Records::Trades(a), Records::Trades(b)) => a.extend(b),
            _ => return Err(failed("record type does not match the dataset")),
        }
    }
    Ok(all)
}

/// Saves sorted records as a new part, unless there are none.
fn save(dir: &Path, partition: i64, seq: u64, records: &Records) -> Result<Option<Part>> {
    let times = times(records)?;
    let (Some(first), Some(last)) = (times.iter().min(), times.iter().max()) else {
        return Ok(None);
    };
    fs::create_dir_all(dir).map_err(failed)?;
    let path = dir.join(format!("{partition}.{seq}.{}.{}.parquet", first.0, last.0));
    columns::save(&path, records)?;
    Ok(Some(Part {
        path,
        partition,
        seq,
        first: first.0,
        last: last.0,
    }))
}

fn remove(parts: &[Part]) -> Result<()> {
    parts
        .iter()
        .try_for_each(|p| fs::remove_file(&p.path).map_err(failed))
}

impl ParquetStore {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).map_err(failed)?;
        let lock = fs::File::create(root.join("lock")).map_err(failed)?;
        lock.try_lock()
            .map_err(|e| failed(format!("cache directory is in use by another store: {e}")))?;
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
            _lock: lock,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes `new` over `range` within one partition. Only the parts that
    /// overlap are read; a plain append reads none.
    fn rewrite_partition(
        dir: &Path,
        kind: DataKind,
        partition: i64,
        range: TimeRange,
        new: &Records,
    ) -> Result<()> {
        let parts: Vec<Part> = list(dir, partition_span(kind))?
            .into_iter()
            .filter(|p| p.partition == partition)
            .collect();
        let mut next = parts.iter().map(|p| p.seq).max().unwrap_or(0) + 1;
        let (overlapping, kept): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(|p| p.overlaps(range));
        let mut records = load_all(&overlapping, kind)?;
        merge::replace(&mut records, range, new)?;
        let mut current = save(dir, partition, next, &records)?;
        remove(&overlapping)?;

        // Merge with the part before while it is not much larger, which keeps
        // the number of parts small at a logarithmic cost per record.
        let mut earlier: Vec<Part> = kept;
        while let Some(part) = current.take() {
            earlier.retain(|p| p.first < part.first);
            let Some(before) = earlier.pop() else { break };
            if part.size()?.saturating_mul(2) < before.size()? {
                break;
            }
            let pair = [before, part];
            next += 1;
            current = save(dir, partition, next, &load_all(&pair, kind)?)?;
            remove(&pair)?;
        }
        Ok(())
    }

    fn rewrite(&self, dataset: &Dataset, range: TimeRange, new: &Records) -> Result<()> {
        let dir = self.root.join("data").join(relative_dir(dataset)?);
        let span = partition_span(dataset.kind);
        let mut touched: BTreeSet<i64> = list(&dir, span)?
            .iter()
            .filter(|p| p.overlaps(range))
            .map(|p| p.partition)
            .collect();
        let times = times(new)?;
        touched.extend(
            times
                .into_iter()
                .filter(|t| range.contains(*t))
                .map(|t| partition_of(t, span)),
        );
        for start in touched {
            let part = TimeRange {
                start: range.start.max(Timestamp(start)),
                end: range.end.min(Timestamp(start.saturating_add(span))),
            };
            Self::rewrite_partition(&dir, dataset.kind, start, part, new)?;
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
        let parts: Vec<Part> = list(&dir, partition_span(dataset.kind))?
            .into_iter()
            .filter(|p| p.overlaps(range))
            .collect();
        let mut all = load_all(&parts, dataset.kind)?;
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
                .and_then(|mut q| q.execute(params![e.provider.0, e.instrument.as_str(), e.received.0, text]))
                .map_err(failed)?;
            keys.insert((&e.provider.0, e.instrument.as_str()));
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
                    query.instrument.as_str(),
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
