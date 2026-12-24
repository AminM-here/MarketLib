use std::time::Duration;

use async_trait::async_trait;

use crate::{Bar, Error, Instrument, ProviderId, Resolution, Result, TimeRange, Trade};

/// What a provider offers.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Capabilities {
    /// Native bar lengths.
    pub bars: Vec<Resolution>,
    pub trades: bool,
    /// How long after the fact data is reliably published.
    pub publish_delay: Duration,
    /// Minimum pause between calls, to respect rate limits.
    pub min_request_interval: Duration,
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
}
