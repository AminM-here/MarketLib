# Using MarketLib

Retrieve, cache and stream market data from Rust.

- [Add it to a project](#add-it-to-a-project)
- [Examples](#examples)
- [Providers](#providers)
- [API tokens](#api-tokens)
- [API reference](#api-reference)
- [Limits](#limits)

## Add it to a project
These pages describe the `development` branch. The `v0.1.0` release is older and lacks some of what is shown here.

```toml
[dependencies]
marketlib-core = { git = "https://github.com/AminM-here/MarketLib", branch = "development" }
marketlib-adapters = { git = "https://github.com/AminM-here/MarketLib", branch = "development" }
marketlib-storage = { git = "https://github.com/AminM-here/MarketLib", branch = "development" }
futures = "0.3"
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

## Examples

### Get bars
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

### Choose providers and caching
```rust
use marketlib_core::{BarQuery, CachePolicy, ProviderChoice, ProviderId};

fn only_wallex_offline(query: BarQuery) -> BarQuery {
    query
        .provider(ProviderChoice::Prefer(vec![ProviderId::new("wallex")]))
        .cache(CachePolicy::Offline) // or Default, Refresh
}
```

Tokens are optional; see [API tokens](#api-tokens).

## Providers
| Id | Instruments | Native bars | Trade history |
|---|---|---|---|
| `coinbase` | `BTC/USD` | 1m, 5m, 15m, 1h, 6h, 1d | Yes, slow for old data |
| `nobitex` | `BTC/IRT`, `BTC/USDT` | 1m, 5m, 15m, 30m, 1h | Latest only |
| `wallex` | `BTC/IRT`, `BTC/USDT` | 1m, 1h | Latest only |
| `bitpin` | `BTC/IRT`, `BTC/USDT` | 1m, 5m, 15m, 30m, 1h | Latest only |
| `ramzinex` | `BTC/IRT`, `BTC/USDT` | 1m, 5m, 15m, 30m | Latest only |
| `abantether` | `USDT/IRT` only | 1h | None |
| `fake` | `FAKE/USD` | 1m | Synthetic |

## API reference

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

### Instruments
`Instrument::new("BTC/USD")` checks the text and returns a market with `base()` and `quote()`. `btc-usd` names the same market. Markets with different quote currencies are never substituted for each other.

### Queries
| Call | Purpose |
|---|---|
| `BarQuery::new(instrument, resolution, range)` | Ask for bars |
| `TradeQuery::new(instrument, range)` | Ask for trades |
| `.provider(ProviderChoice)` | `Any` (default) or `Prefer(list)` |
| `.cache(CachePolicy)` | `Default`, `Offline` or `Refresh` |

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

- `order_book` works with every provider except `abantether`. The other live calls work with `coinbase` and `fake`.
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

## API tokens
All market data used here is public, so **tokens are optional**. A token may give you higher rate limits; it does not add data. Use a read-only key without trading or withdrawal rights.

| Provider | In Rust | Environment variables (server, Python, `from_env`) |
|---|---|---|
| Nobitex | `with_token(token)` | `NOBITEX_TOKEN` |
| Wallex | `with_token(api_key)` | `WALLEX_API_KEY` |
| Bitpin | `with_credentials(key, secret)` or `with_token(access_token)` | `BITPIN_API_KEY`, `BITPIN_SECRET_KEY` |
| Ramzinex | `with_credentials(key, secret)` | `RAMZINEX_API_KEY`, `RAMZINEX_SECRET` |
| Aban Tether | `with_token(api_key)` | `ABANTETHER_API_KEY` |
| Coinbase | Not supported (needs request signing) | none |

```rust
use marketlib_adapters::nobitex::Nobitex;

fn with_token(token: &str) -> marketlib_core::Result<Nobitex> {
    Nobitex::new()?.with_token(token)
}
```
In Python, `MarketEnv(..., tokens={"nobitex": "..."})` also works for Nobitex, Wallex and Aban Tether.

Tokens are sent only over HTTPS to that provider, redirects are not followed, and they are never written to the cache or to error messages.

## Limits
- One process at a time may use a cache folder.
- A request for trades older than a provider lists fails with `Error::Unavailable`.
