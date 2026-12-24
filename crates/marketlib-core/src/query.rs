use crate::{DataKind, Instrument, ProviderId, Resolution, TimeRange};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderChoice {
    /// Registration order.
    #[default]
    Any,
    /// Only these, tried in this order.
    Prefer(Vec<ProviderId>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CachePolicy {
    /// Use the cache and fetch what is missing.
    #[default]
    Default,
    /// Never contact a provider; fail if data is missing.
    Offline,
    /// Fetch again and replace what is cached.
    Refresh,
}

/// The general form of a query.
#[derive(Debug, Clone)]
pub struct Request {
    pub instrument: Instrument,
    pub kind: DataKind,
    pub range: TimeRange,
    pub provider: ProviderChoice,
    pub cache: CachePolicy,
}

pub trait Query {
    fn request(&self) -> Request;
}

impl Query for Request {
    fn request(&self) -> Request {
        self.clone()
    }
}

macro_rules! options {
    () => {
        pub fn provider(mut self, choice: ProviderChoice) -> Self {
            self.0.provider = choice;
            self
        }

        pub fn cache(mut self, policy: CachePolicy) -> Self {
            self.0.cache = policy;
            self
        }
    };
}

fn request(instrument: Instrument, kind: DataKind, range: TimeRange) -> Request {
    Request {
        instrument,
        kind,
        range,
        provider: ProviderChoice::Any,
        cache: CachePolicy::Default,
    }
}

#[derive(Debug, Clone)]
pub struct BarQuery(Request);

impl BarQuery {
    pub fn new(instrument: Instrument, resolution: Resolution, range: TimeRange) -> Self {
        Self(request(instrument, DataKind::Bars(resolution), range))
    }
    options!();
}

#[derive(Debug, Clone)]
pub struct TradeQuery(Request);

impl TradeQuery {
    pub fn new(instrument: Instrument, range: TimeRange) -> Self {
        Self(request(instrument, DataKind::Trades, range))
    }
    options!();
}

impl Query for BarQuery {
    fn request(&self) -> Request {
        self.0.clone()
    }
}

impl Query for TradeQuery {
    fn request(&self) -> Request {
        self.0.clone()
    }
}
