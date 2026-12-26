use std::time::Duration;

use async_trait::async_trait;
use futures::stream::BoxStream;

use crate::{
    Bar, Channel, Error, Feed, Instrument, InstrumentInfo, OrderBook, ProviderId, Resolution, Result,
    TimeRange, Trade,
};

/// What a provider offers.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Capabilities {
    /// Native bar lengths.
    pub bars: Vec<Resolution>,
    pub trades: bool,
    /// Live channels offered.
    pub channels: Vec<Channel>,
    /// Deepest book snapshot, if limited.
    pub book_depth: Option<usize>,
    /// How long after the fact data is reliably published.
    pub publish_delay: Duration,
    /// Minimum pause between calls, to respect rate limits.
    pub min_request_interval: Duration,
    /// The adapter retries each request itself, so whole fetches are not retried.
    pub retries_requests: bool,
}

/// A data source. Implement the fetch methods your source supports.
///
/// A fetch must return everything the source has in `range`, following
/// pagination, or fail. A partial success would be cached as complete.
#[async_trait]
pub trait Adapter: Send + Sync {
    fn id(&self) -> ProviderId;

    fn capabilities(&self) -> Capabilities;

    async fn instruments(&self) -> Result<Vec<Instrument>>;

    async fn fetch_bars(
        &self,
        _instrument: &Instrument,
        _resolution: Resolution,
        _range: TimeRange,
    ) -> Result<Vec<Bar>> {
        Err(Error::NoProvider)
    }

    async fn fetch_trades(&self, _instrument: &Instrument, _range: TimeRange) -> Result<Vec<Trade>> {
        Err(Error::NoProvider)
    }

    async fn instrument(&self, _instrument: &Instrument) -> Result<InstrumentInfo> {
        Err(Error::Unavailable("instrument rules".into()))
    }

    async fn order_book(&self, _instrument: &Instrument, _depth: usize) -> Result<OrderBook> {
        Err(Error::Unavailable("order book".into()))
    }

    /// One live connection. It should end, or fail with `Error::Transient`,
    /// when the connection breaks; the caller reconnects.
    async fn stream(
        &self,
        _instruments: &[Instrument],
        _channels: &[Channel],
    ) -> Result<BoxStream<'static, Result<Feed>>> {
        Err(Error::Unavailable("live stream".into()))
    }
}
