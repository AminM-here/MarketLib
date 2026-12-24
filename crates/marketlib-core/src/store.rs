use crate::{Bar, Instrument, ProviderId, Resolution, Result, TimeRange, Timestamp, Trade};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DataKind {
    Bars(Resolution),
    Trades,
}

/// One stored series. Providers are never mixed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Dataset {
    pub provider: ProviderId,
    pub instrument: Instrument,
    pub kind: DataKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Records {
    Bars(Vec<Bar>),
    Trades(Vec<Trade>),
}

impl Records {
    pub fn len(&self) -> usize {
        match self {
            Records::Bars(v) => v.len(),
            Records::Trades(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Keeps records inside `range`, in time order. Bars are unique by time.
    pub fn normalize(&mut self, range: TimeRange) {
        match self {
            Records::Bars(v) => {
                v.retain(|b| range.contains(b.time));
                v.sort_by_key(|b| b.time);
                v.dedup_by_key(|b| b.time);
            }
            Records::Trades(v) => {
                v.retain(|t| range.contains(t.time));
                v.sort_by_key(|t: &Trade| -> (Timestamp, u64) { (t.time, t.id) });
            }
        }
    }
}

/// Persists series and remembers which ranges have been fetched.
/// Calls may block; `MarketEnv` runs them off the async threads.
pub trait Store: Send + Sync {
    /// Fetched ranges: sorted and non-overlapping.
    fn coverage(&self, dataset: &Dataset) -> Result<Vec<TimeRange>>;

    /// Replaces everything in `range` with `records` and marks it fetched.
    fn write(&self, dataset: &Dataset, range: TimeRange, records: &Records) -> Result<()>;

    fn read(&self, dataset: &Dataset, range: TimeRange) -> Result<Records>;

    /// Removes the data and fetched marks in `range`.
    fn invalidate(&self, dataset: &Dataset, range: TimeRange) -> Result<()>;
}
