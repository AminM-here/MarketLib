//! The public API. Loading lives in `load`, real-time watching in `watch`.

mod live;
mod load;
mod watch;

use std::{sync::Arc, time::Duration};

pub use live::{LiveBook, Subscription};

use futures::{stream::BoxStream, TryStreamExt};

use crate::{
    Adapter, Capabilities, Clock, DataKind, Error, Instrument, ProviderId, Query, Records, Result, Store,
    SystemClock, TimeRange,
};

/// How a chunk's data was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Source {
    Native,
    /// Bars built locally from finer data.
    Built(DataKind),
}

/// A time-ordered piece of a series.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Chunk {
    pub provider: ProviderId,
    pub source: Source,
    /// What the records are.
    pub kind: DataKind,
    /// The period this chunk answers for.
    pub range: TimeRange,
    pub records: Records,
}

pub type ChunkStream = BoxStream<'static, Result<Chunk>>;

/// Fetched and missing parts of a query, for one provider.
#[derive(Debug, Clone)]
pub struct Coverage {
    pub provider: ProviderId,
    pub covered: Vec<TimeRange>,
    pub missing: Vec<TimeRange>,
}

struct Provider {
    adapter: Arc<dyn Adapter>,
    last_call: tokio::sync::Mutex<Option<tokio::time::Instant>>,
    health: std::sync::Mutex<crate::Health>,
}

struct Inner {
    providers: Vec<Provider>,
    store: Arc<dyn Store>,
    clock: Arc<dyn Clock>,
    attempts: u32,
    retry_delay: Duration,
    trade_poll: Duration,
    recheck: Duration,
}

/// Entry point to market data. Cheap to clone.
#[derive(Clone)]
pub struct MarketEnv {
    inner: Arc<Inner>,
}

pub struct Builder {
    adapters: Vec<Arc<dyn Adapter>>,
    store: Arc<dyn Store>,
    clock: Arc<dyn Clock>,
    attempts: u32,
    retry_delay: Duration,
    trade_poll: Duration,
    recheck: Duration,
}

impl Builder {
    pub fn adapter(mut self, adapter: impl Adapter + 'static) -> Self {
        self.adapters.push(Arc::new(adapter));
        self
    }

    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Tries per fetch for temporary failures, with a doubling delay.
    pub fn retry(mut self, attempts: u32, delay: Duration) -> Self {
        self.attempts = attempts.max(1);
        self.retry_delay = delay;
        self
    }

    /// How often `watch` polls for new trades.
    pub fn trade_poll(mut self, interval: Duration) -> Self {
        self.trade_poll = interval;
        self
    }

    /// How long a period without data is asked for again, in case the provider
    /// publishes late. Default: one hour.
    pub fn recheck(mut self, window: Duration) -> Self {
        self.recheck = window;
        self
    }

    pub fn build(self) -> Result<MarketEnv> {
        let mut providers: Vec<Provider> = Vec::new();
        for adapter in self.adapters {
            if providers.iter().any(|p| p.adapter.id() == adapter.id()) {
                return Err(Error::Invalid(format!("duplicate provider {}", adapter.id())));
            }
            providers.push(Provider {
                adapter,
                last_call: Default::default(),
                health: Default::default(),
            });
        }
        Ok(MarketEnv {
            inner: Arc::new(Inner {
                providers,
                store: self.store,
                clock: self.clock,
                attempts: self.attempts,
                retry_delay: self.retry_delay,
                trade_poll: self.trade_poll,
                recheck: self.recheck,
            }),
        })
    }
}

impl MarketEnv {
    pub fn builder(store: impl Store + 'static) -> Builder {
        Builder {
            adapters: Vec::new(),
            store: Arc::new(store),
            clock: Arc::new(SystemClock),
            attempts: 3,
            retry_delay: Duration::from_millis(500),
            trade_poll: Duration::from_secs(1),
            recheck: Duration::from_secs(3_600),
        }
    }

    /// Streams bars. Only closed bars are returned.
    pub fn bars(&self, query: crate::BarQuery) -> ChunkStream {
        load::stream(self.inner.clone(), query.request())
    }

    pub fn trades(&self, query: crate::TradeQuery) -> ChunkStream {
        load::stream(self.inner.clone(), query.request())
    }

    pub fn providers(&self) -> Vec<(ProviderId, Capabilities)> {
        let providers = self.inner.providers.iter();
        providers
            .map(|p| (p.adapter.id(), p.adapter.capabilities()))
            .collect()
    }

    pub async fn instruments(&self, provider: &ProviderId) -> Result<Vec<Instrument>> {
        let found = self.inner.providers.iter().find(|p| &p.adapter.id() == provider);
        found.ok_or(Error::NoProvider)?.adapter.instruments().await
    }

    /// Downloads into the cache without returning data.
    pub async fn prefetch(&self, query: impl Query) -> Result<()> {
        let mut chunks = load::stream(self.inner.clone(), query.request());
        while chunks.try_next().await?.is_some() {}
        Ok(())
    }

    /// Cache state for each provider that could serve the query.
    pub async fn coverage(&self, query: impl Query) -> Result<Vec<Coverage>> {
        load::coverage(&self.inner, &query.request()).await
    }

    /// Drops cached data behind the query, for every provider it allows.
    pub async fn invalidate(&self, query: impl Query) -> Result<()> {
        load::invalidate(&self.inner, &query.request()).await
    }

    /// Streams data from `query`'s start onwards, waiting for new data.
    /// The query's end and cache policy are ignored. Gaps are filled first.
    /// The stream continues after temporary errors and ends on any other.
    pub fn watch(&self, query: impl Query) -> ChunkStream {
        watch::stream(self.inner.clone(), query.request())
    }
}
