//! Domain types, extension traits and [`MarketEnv`], the MarketLib API.

mod adapter;
mod clock;
mod env;
mod error;
mod live;
mod query;
mod store;
mod time;
mod types;
mod value;

pub use adapter::{Adapter, Capabilities};
pub use clock::{Clock, SystemClock};
pub use env::{Builder, Chunk, ChunkStream, Coverage, LiveBook, MarketEnv, Source, Subscription};
pub use error::{Error, Result};
pub use live::{
    Channel, Event, EventData, Feed, Gap, Health, InstrumentInfo, Level, OrderBook, RecordedQuery,
    SubscribeOptions,
};
pub use query::{BarQuery, CachePolicy, ProviderChoice, Query, Request, TradeQuery};
pub use store::{DataKind, Dataset, Records, Store};
pub use time::{Resolution, TimeRange, Timestamp};
pub use types::{aggregate, Bar, Instrument, ProviderId, Trade};
pub use value::{Price, Quantity, SCALE};
