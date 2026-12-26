use std::{collections::HashMap, sync::Mutex};

use marketlib_core::{DataKind, Dataset, Event, RecordedQuery, Records, Result, Store, TimeRange, Timestamp};

use crate::merge;

struct Series {
    covered: Vec<TimeRange>,
    records: Records,
}

/// Keeps everything in memory. Nothing survives a restart.
#[derive(Default)]
pub struct MemoryStore {
    series: Mutex<HashMap<Dataset, Series>>,
    events: Mutex<(u64, Vec<(u64, Event)>)>,
}

pub(crate) fn empty(kind: DataKind) -> Records {
    match kind {
        DataKind::Trades => Records::Trades(Vec::new()),
        _ => Records::Bars(Vec::new()),
    }
}

impl MemoryStore {
    fn with<T>(&self, dataset: &Dataset, job: impl FnOnce(&mut Series) -> Result<T>) -> Result<T> {
        let mut all = self.series.lock().unwrap_or_else(|e| e.into_inner());
        let series = all.entry(dataset.clone()).or_insert_with(|| Series {
            covered: Vec::new(),
            records: empty(dataset.kind),
        });
        job(series)
    }
}

impl Store for MemoryStore {
    fn coverage(&self, dataset: &Dataset) -> Result<Vec<TimeRange>> {
        self.with(dataset, |s| Ok(s.covered.clone()))
    }

    fn write(&self, dataset: &Dataset, range: TimeRange, records: &Records) -> Result<()> {
        self.with(dataset, |s| {
            merge::replace(&mut s.records, range, records)?;
            merge::add(&mut s.covered, range);
            Ok(())
        })
    }

    fn read(&self, dataset: &Dataset, range: TimeRange) -> Result<Records> {
        self.with(dataset, |s| {
            let mut records = s.records.clone();
            records.normalize(range);
            Ok(records)
        })
    }

    fn invalidate(&self, dataset: &Dataset, range: TimeRange) -> Result<()> {
        self.with(dataset, |s| {
            merge::remove(&mut s.covered, range);
            merge::replace(&mut s.records, range, &empty(dataset.kind))
        })
    }

    fn append_events(&self, events: &[Event], keep_from: Timestamp) -> Result<()> {
        let mut log = self.events.lock().unwrap_or_else(|e| e.into_inner());
        for event in events {
            log.0 += 1;
            let id = log.0;
            log.1.push((id, event.clone()));
        }
        log.1.retain(|(_, e)| {
            let same = events
                .iter()
                .any(|n| n.provider == e.provider && n.instrument == e.instrument);
            !same || e.received >= keep_from
        });
        Ok(())
    }

    fn read_events(&self, query: &RecordedQuery, after: u64, limit: usize) -> Result<Vec<(u64, Event)>> {
        let log = self.events.lock().unwrap_or_else(|e| e.into_inner());
        Ok(log
            .1
            .iter()
            .filter(|(id, e)| {
                *id > after
                    && e.provider == query.provider
                    && e.instrument == query.instrument
                    && query.range.contains(e.received)
            })
            .take(limit)
            .cloned()
            .collect())
    }
}
