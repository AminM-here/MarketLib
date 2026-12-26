//! Types for live data and order books.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Instrument, Price, ProviderId, Quantity, TimeRange, Timestamp, Trade};

/// One price level of a book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub price: Price,
    pub quantity: Quantity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderBook {
    pub time: Timestamp,
    /// Best (highest) first.
    pub bids: Vec<Level>,
    /// Best (lowest) first.
    pub asks: Vec<Level>,
    pub sequence: Option<u64>,
}

/// Trading rules of an instrument on one exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentInfo {
    pub instrument: Instrument,
    /// Smallest price increment.
    pub price_step: Price,
    /// Smallest quantity increment.
    pub quantity_step: Quantity,
    /// Smallest order quantity, if the exchange states one.
    pub min_quantity: Option<Quantity>,
    /// Smallest order value in the quote currency, if stated.
    pub min_notional: Option<Price>,
    pub trading: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Channel {
    Trades,
    /// Best bid and ask.
    Quotes,
    /// A book snapshot followed by updates.
    Book,
}

/// A break in a live feed: data may be missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Gap {
    Disconnected,
    /// The exchange feed skipped messages.
    Missed(u64),
    /// The consumer or recorder was too slow.
    Dropped(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EventData {
    Trade(Trade),
    Quote {
        bid: Level,
        ask: Level,
    },
    BookSnapshot(OrderBook),
    /// New quantities at these prices; zero removes the level.
    BookUpdate {
        bids: Vec<Level>,
        asks: Vec<Level>,
    },
    Gap(Gap),
}

/// What an adapter's feed yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub instrument: Instrument,
    pub exchange_time: Timestamp,
    pub sequence: Option<u64>,
    pub data: EventData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub provider: ProviderId,
    pub instrument: Instrument,
    pub exchange_time: Timestamp,
    pub received: Timestamp,
    pub sequence: Option<u64>,
    pub data: EventData,
}

#[derive(Debug, Clone)]
pub struct SubscribeOptions {
    /// Events held for a slow consumer before dropping.
    pub buffer: usize,
    /// Store events, keeping them this long.
    pub record: Option<Duration>,
}

impl Default for SubscribeOptions {
    fn default() -> Self {
        Self {
            buffer: 10_000,
            record: None,
        }
    }
}

/// Live-feed state of one provider since the environment was built.
#[derive(Debug, Clone, Default)]
pub struct Health {
    /// Feeds currently connected.
    pub connected: usize,
    pub events: u64,
    pub gaps: u64,
    /// Events lost to slow consumers or recording.
    pub dropped: u64,
    pub last_event: Option<Timestamp>,
    /// Arrival minus exchange time of the last event, including clock error.
    pub lag: Option<Duration>,
    pub last_error: Option<String>,
}

/// Recorded events of one instrument, selected by arrival time.
#[derive(Debug, Clone)]
pub struct RecordedQuery {
    pub provider: ProviderId,
    pub instrument: Instrument,
    pub range: TimeRange,
}

impl RecordedQuery {
    pub fn new(provider: ProviderId, instrument: Instrument, range: TimeRange) -> Self {
        Self {
            provider,
            instrument,
            range,
        }
    }
}
