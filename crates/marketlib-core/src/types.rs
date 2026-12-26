use std::fmt;

use crate::{Price, Quantity, Resolution, Timestamp};

/// A symbol as written by the user, such as `BTC/USDT`. Adapters translate it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Instrument(pub String);

impl Instrument {
    pub fn new(symbol: impl Into<String>) -> Self {
        Self(symbol.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProviderId(pub String);

impl ProviderId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    /// Opening time.
    pub time: Timestamp,
    pub open: Price,
    pub high: Price,
    pub low: Price,
    pub close: Price,
    pub volume: Quantity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Trade {
    pub time: Timestamp,
    pub price: Price,
    pub quantity: Quantity,
    /// Provider's trade number, used to order trades sharing a timestamp.
    pub id: u64,
}

impl From<Trade> for Bar {
    fn from(t: Trade) -> Self {
        Bar {
            time: t.time,
            open: t.price,
            high: t.price,
            low: t.price,
            close: t.price,
            volume: t.quantity,
        }
    }
}

/// Combines time-ordered bars into bars of length `resolution`.
/// Periods without input produce no bar.
pub fn aggregate(input: impl IntoIterator<Item = Bar>, resolution: Resolution) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for bar in input {
        let time = bar.time.align_down(resolution);
        match out.last_mut() {
            Some(last) if last.time == time => {
                last.high = last.high.max(bar.high);
                last.low = last.low.min(bar.low);
                last.close = bar.close;
                last.volume = Quantity(last.volume.0.saturating_add(bar.volume.0));
            }
            _ => out.push(Bar { time, ..bar }),
        }
    }
    out
}
