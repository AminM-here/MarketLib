//! Domain types, extension traits and [`MarketEnv`], the MarketLib API.

mod adapter;
mod clock;
mod env;
mod error;
mod query;
mod store;
mod time;
mod types;
mod value;

pub use adapter::{Adapter, Capabilities};
pub use clock::{Clock, SystemClock};
pub use env::{Builder, Chunk, ChunkStream, Coverage, MarketEnv, Source};
pub use error::{Error, Result};
pub use query::{BarQuery, CachePolicy, ProviderChoice, Query, Request, TradeQuery};
pub use store::{DataKind, Dataset, Records, Store};
pub use time::{Resolution, TimeRange, Timestamp};
pub use types::{aggregate, Bar, Instrument, ProviderId, Trade};
pub use value::{Price, Quantity, SCALE};
