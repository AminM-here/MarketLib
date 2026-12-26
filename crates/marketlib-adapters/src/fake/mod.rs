//! Deterministic synthetic data for tests and examples. Not real prices.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use async_trait::async_trait;
use futures::stream::BoxStream;
mod live;

use marketlib_core::{
    aggregate, Adapter, Bar, Capabilities, Channel, Error, Feed, Instrument, InstrumentInfo, OrderBook,
    Price, ProviderId, Quantity, Resolution, Result, TimeRange, Timestamp, Trade, SCALE,
};

pub const SYMBOL: &str = "FAKE/USD";
/// Seconds between trades.
const STEP: i64 = 10;

/// Clones share their counters, so a test can keep a handle.
#[derive(Clone)]
pub struct FakeAdapter {
    id: String,
    bars: Vec<Resolution>,
    calls: Arc<AtomicUsize>,
    failures: Arc<AtomicUsize>,
    disconnect_after: Arc<AtomicUsize>,
}

impl Default for FakeAdapter {
    fn default() -> Self {
        Self::new("fake")
    }
}

impl FakeAdapter {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            bars: vec![Resolution::MINUTE],
            calls: Default::default(),
            failures: Default::default(),
            disconnect_after: Arc::new(AtomicUsize::new(usize::MAX)),
        }
    }

    /// Sets the native bar lengths. Empty means trades only.
    pub fn with_bars(mut self, bars: Vec<Resolution>) -> Self {
        self.bars = bars;
        self
    }

    /// Number of fetches made so far.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Makes the next `n` fetches fail temporarily.
    pub fn fail_next(&self, n: usize) {
        self.failures.store(n, Ordering::SeqCst);
    }

    /// Makes the next live connection break after `n` messages.
    pub fn disconnect_after(&self, n: usize) {
        self.disconnect_after.store(n, Ordering::SeqCst);
    }

    fn check(&self, instrument: &Instrument) -> Result<()> {
        if instrument.as_str() != SYMBOL {
            return Err(Error::UnknownInstrument(instrument.to_string()));
        }
        Ok(())
    }

    fn begin(&self, instrument: &Instrument) -> Result<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let failing = self
            .failures
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
        if failing.is_ok() {
            return Err(Error::Transient("injected".into()));
        }
        if instrument.as_str() != SYMBOL {
            return Err(Error::UnknownInstrument(instrument.to_string()));
        }
        Ok(())
    }

    fn generate(range: TimeRange) -> impl Iterator<Item = Trade> {
        let step = Timestamp::from_secs(STEP).0;
        let first = range.start.0.max(0).div_euclid(step);
        let unit = 10i128.pow(SCALE);
        (first..)
            .map(move |k| Trade {
                time: Timestamp(k * step),
                price: Price((10_000 + i128::from(k % 50)) * unit / 100),
                quantity: Quantity(unit),
                id: k as u64,
            })
            .skip_while(move |t| t.time < range.start)
            .take_while(move |t| t.time < range.end)
    }
}

#[async_trait]
impl Adapter for FakeAdapter {
    fn id(&self) -> ProviderId {
        ProviderId::new(self.id.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.bars = self.bars.clone();
        caps.trades = true;
        caps.channels = vec![Channel::Trades, Channel::Quotes, Channel::Book];
        caps
    }

    async fn instruments(&self) -> Result<Vec<Instrument>> {
        Ok(vec![Instrument::new(SYMBOL)?])
    }

    async fn instrument(&self, instrument: &Instrument) -> Result<InstrumentInfo> {
        self.rules(instrument)
    }

    async fn order_book(&self, instrument: &Instrument, depth: usize) -> Result<OrderBook> {
        self.check(instrument)?;
        Ok(live::book(depth))
    }

    async fn stream(
        &self,
        instruments: &[Instrument],
        channels: &[Channel],
    ) -> Result<BoxStream<'static, Result<Feed>>> {
        self.feed(instruments, channels)
    }

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        self.begin(instrument)?;
        // Cover the last bar completely, even if the range ends inside it.
        let whole = TimeRange {
            start: range.start,
            end: range.end.align_up(resolution),
        };
        Ok(aggregate(Self::generate(whole).map(Bar::from), resolution))
    }

    async fn fetch_trades(&self, instrument: &Instrument, range: TimeRange) -> Result<Vec<Trade>> {
        self.begin(instrument)?;
        Ok(Self::generate(range).collect())
    }
}
