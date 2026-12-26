# Usage

## API

### Setup
| Call | Purpose |
|---|---|
| `MarketEnv::builder(store)` | Start configuring, with a storage backend |
| `.adapter(adapter)` | Register a provider; order sets the fallback order |
| `.retry(attempts, delay)` | Retries for temporary failures |
| `.trade_poll(interval)` | How often `watch` checks for trades |
| `.recheck(window)` | How long empty periods are asked for again (default 1 hour) |
| `.clock(clock)` | Replace the time source |
| `.build()` | Create the `MarketEnv` |

### Market data
| Call | Returns |
|---|---|
| `env.bars(BarQuery)` | Stream of bar chunks |
| `env.trades(TradeQuery)` | Stream of trade chunks |
| `env.watch(query)` | Stream from the range start onwards, following new data |

### Live data and order books
These name one provider, with no fallback.

| Call | Returns |
|---|---|
| `env.subscribe(&provider, instruments, channels).await` | Stream of live events |
| `env.subscribe_with(&provider, instruments, channels, SubscribeOptions)` | The same, with a buffer size and recording |
| `env.order_book(&provider, &instrument, depth).await` | Current order book |
| `env.live_book(&provider, &instrument, depth).await` | `LiveBook`, with `snapshot()` and `changed().await` |
| `env.instrument(&provider, &instrument).await` | Price and quantity steps, minimums, trading status |
| `env.health(&provider)` | Connections, events, gaps, drops, lag, last error |
| `env.recorded(RecordedQuery)` | Stream of recorded events, in pages |

| Type | Values |
|---|---|
| `Channel` | `Trades`, `Quotes`, `Book` |
| `EventData` | `Trade`, `Quote`, `BookSnapshot`, `BookUpdate`, `Gap` |
| `Gap` | `Disconnected`, `Missed(n)`, `Dropped(n)` |

- `order_book` works with every provider. The other live calls work with `coinbase` and `fake`.
- A broken connection is reopened and reported as a `Gap`; lost data is not backfilled.
- Dropping a subscription or live book closes its connection. Each one opens its own.
- Recording is off unless `SubscribeOptions::record` gives a retention time.

### Discovery
| Call | Returns |
|---|---|
| `env.providers()` | Providers and their capabilities |
| `env.instruments(&provider).await` | Symbols of one provider |

### Cache
| Call | Purpose |
|---|---|
| `env.prefetch(query).await` | Download without returning data |
| `env.coverage(query).await` | Cached and missing ranges |
| `env.invalidate(query).await` | Drop cached data |

### Instruments
`Instrument::new("BTC/USD")` checks the text and returns a market with `base()` and `quote()`. `btc-usd` names the same market. `BTC/USD`, `BTC/USDT` and `BTC/IRT` are different markets and are never substituted for each other.

**Data cached before this type existed:** series stored as `BASE/QUOTE` in capitals are still used. Data under other spellings (such as `BTC-USD`) is no longer read; delete its folder under `data/<provider>/` and let it be fetched again. Events recorded under another spelling stay in `index.sqlite`; rename them in the `events` table's `instrument` column to keep them.

### Queries
| Call | Purpose |
|---|---|
| `BarQuery::new(instrument, resolution, range)` | Ask for bars |
| `TradeQuery::new(instrument, range)` | Ask for trades |
| `.provider(ProviderChoice)` | `Any` (default) or `Prefer(list)` |
| `.cache(CachePolicy)` | `Default`, `Offline` or `Refresh` |

### Results
| Type | Fields |
|---|---|
| `Chunk` | `provider`, `source`, `kind`, `range`, `records` |
| `Coverage` | `provider`, `covered`, `missing` |
| `Bar` | `time`, `open`, `high`, `low`, `close`, `volume` |
| `Trade` | `time`, `price`, `quantity`, `id` |

### Errors
| `Error` | Meaning |
|---|---|
| `Transient` | Temporary failure, worth retrying |
| `Provider` | The provider failed |
| `Storage` | The cache failed |
| `UnknownInstrument` | No such symbol |
| `NoProvider` | No provider can serve the request |
| `Unavailable` | The provider does not offer this data |
| `NotCached` | Offline query for missing data |
| `Invalid` | Bad input |

## Add it to a project
```toml
[dependencies]
marketlib-core = { git = "https://github.com/AminM-here/MarketLib", branch = "development" }
marketlib-adapters = { git = "https://github.com/AminM-here/MarketLib", branch = "development" }
marketlib-storage = { git = "https://github.com/AminM-here/MarketLib", branch = "development" }
futures = "0.3"
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

## Get bars
```rust
use futures::TryStreamExt;
use marketlib_adapters::{coinbase::Coinbase, wallex::Wallex};
use marketlib_core::{BarQuery, Instrument, MarketEnv, Records, Resolution, TimeRange, Timestamp};
use marketlib_storage::ParquetStore;

#[tokio::main]
async fn main() -> marketlib_core::Result<()> {
    let env = MarketEnv::builder(ParquetStore::open("data")?)
        .adapter(Coinbase::new()?) // registration order is the fallback order
        .adapter(Wallex::new()?)
        .build()?;

    let range = TimeRange::new(
        Timestamp::from_secs(1_760_000_000),
        Timestamp::from_secs(1_760_086_400),
    )?;
    let query = BarQuery::new(Instrument::new("BTC/USD")?, Resolution::HOUR, range);

    let mut chunks = env.bars(query);
    while let Some(chunk) = chunks.try_next().await? {
        if let Records::Bars(bars) = chunk.records {
            for bar in bars {
                println!("{} {}", bar.time.0, bar.close); // time is in nanoseconds
            }
        }
    }
    Ok(())
}
```

The start of a range is included and the end is not. Only closed bars are returned.

## Choose providers and caching
```rust
use marketlib_core::{BarQuery, CachePolicy, ProviderChoice, ProviderId};

fn only_wallex_offline(query: BarQuery) -> BarQuery {
    query
        .provider(ProviderChoice::Prefer(vec![ProviderId::new("wallex")]))
        .cache(CachePolicy::Offline) // or Default, Refresh
}
```

No provider takes a token or API key; all use public data.

## Providers
| Id | Instruments | Native bars | Trade history |
|---|---|---|---|
| `coinbase` | `BTC/USD` | 1m, 5m, 15m, 1h, 6h, 1d | Yes, slow for old data |
| `nobitex` | `BTC/IRT`, `BTC/USDT` | 1m, 5m, 15m, 30m, 1h | Latest only |
| `wallex` | `BTC/IRT`, `BTC/USDT` | 1m, 1h | Latest only |
| `bitpin` | `BTC/IRT`, `BTC/USDT` | Built from trades | Latest only |
| `fake` | `FAKE/USD` | 1m | Synthetic |

## Limits
- One process at a time may use a cache folder.
- A request for trades older than a provider lists fails with `Error::Unavailable`.
