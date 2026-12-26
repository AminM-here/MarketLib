# Usage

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
    let query = BarQuery::new(Instrument::new("BTC/USD"), Resolution::HOUR, range);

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

## Other calls
| Call | Purpose |
|---|---|
| `env.trades(TradeQuery::new(instrument, range))` | Stream trades |
| `env.watch(query)` | Stream from the range start onwards, then keep following |
| `env.providers()` | Registered providers and their capabilities |
| `env.instruments(&ProviderId::new("coinbase")).await` | Symbols of one provider |
| `env.prefetch(query).await` | Download into the cache |
| `env.coverage(query).await` | What is cached and what is missing |
| `env.invalidate(query).await` | Drop cached data |

## Providers
| Id | Instruments | Native bars | Trade history |
|---|---|---|---|
| `coinbase` | `BTC/USD` | 1m, 5m, 15m, 1h, 6h, 1d | Yes, slow for old data |
| `nobitex` | `BTC/IRT`, `BTC/USDT` | 1m, 5m, 15m, 30m, 1h | Latest only |
| `wallex` | `BTC/IRT`, `BTC/USDT` | 1m, 1h | Latest only |
| `bitpin` | `BTC/IRT`, `BTC/USDT` | Built from trades | Latest only |
| `fake` | `FAKE/USD` | 1m | Synthetic |

## Planned API
**Not implemented.** These calls for low-latency use are proposals, and names and signatures may change.

| Call | Purpose |
|---|---|
| `env.instrument(&provider, instrument)` | Tick size, lot size, minimum order, trading status |
| `env.subscribe(&provider, instruments, channels)` | Live trades, quotes and book updates |
| `env.order_book(&provider, instrument, depth)` | Current order book, one request |
| `env.live_book(&provider, instrument, depth)` | Local order book kept in sync with the stream |
| `env.health(&provider)` | Connection state, lag, gaps, dropped events |
| `env.recorded(query)` | Recorded events in their original order |

- These calls name one provider (for `recorded`, inside the query) with no fallback, since books and sequence numbers belong to one exchange.
- `subscribe` delivers events before they are written to disk. It reports disconnects, missed sequence numbers and dropped events in the stream. Dropping the stream unsubscribes.
- Recording is an option on `subscribe`, with a retention limit.
- `env.providers()` will also list each provider's live channels and book depth.
- `env.coverage(query)` will also show gaps in recordings.
- `watch` remains the simple way to follow closed bars and stored trades.
- Replay speed and the virtual clock belong to MarketLab. Order placement, balances and positions are outside `MarketEnv`.

This targets millisecond reaction times, not microsecond high-frequency trading.

## Limits
- One process at a time may use a cache folder.
- `watch` polls; it is not suited to high-frequency trading.
- A request for trades older than a provider lists fails with `Error::Unavailable`.
