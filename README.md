# MarketLib

A Rust library to retrieve, cache and replay market time series, usable from Python. **MarketLab**, built on it, backtests and runs strategies.

> **Status:** early. The Rust core works with Coinbase, Nobitex, Wallex and Bitpin providers (none verified against the live APIs yet); the Python examples below show intended usage that is not built.

## Try it
```sh
cargo test
cargo run -p marketlib-storage --example quickstart
```
Benchmarks use generated data and need no network:
```sh
cargo bench                  # run all
cargo bench --no-run         # only check that they compile
```

Recorded results are in [BENCHMARKS.md](BENCHMARKS.md).

The Rust usage is in [quickstart.rs](crates/marketlib-storage/examples/quickstart.rs).

## Providers
**Coinbase** (public data, no API key). Live check:
```sh
cargo run -p marketlib-storage --example coinbase
```
- Candles: 1m, 5m, 15m, 1h, 6h, 1d; other lengths are built from these.
- Old trades are slow to reach, as Coinbase has no time filter for them.
- Coinbase may publish incomplete history; `CachePolicy::Refresh` fetches it again.

**Nobitex, Wallex, Bitpin** (public data, no API key). Instruments are `BASE/IRT` (**Toman**) or `BASE/USDT`, such as `BTC/IRT`.

| Provider | Native bars | Trades | Response formats taken from |
|---|---|---|---|
| Nobitex | 1m, 5m, 15m, 30m, 1h | Latest only | Search excerpts of official docs and a third-party client |
| Wallex | 1m, 1h | Latest only | Official docs |
| Bitpin | None, built from trades | Latest only | Third-party clients |

- Older trades return an `Unavailable` error instead of a partial result. Collect them with `watch`.
- Bitpin therefore has no history beyond its latest trades.
- Nobitex trades are converted from Rial to Toman.
- A third-party report found Wallex candle volume to be twice the sum of its trades. Unconfirmed.

## Server
A read-only HTTP API. It listens on `127.0.0.1:8080` and has no authentication, so keep it local.
```sh
cargo run -p marketlib-server                    # all real providers
MARKETLIB_FAKE=1 cargo run -p marketlib-server   # synthetic data, offline
curl 'http://127.0.0.1:8080/v1/bars?instrument=BTC/USD&resolution=1h&start=1760000000&end=1760086400'
```
| Route | Returns |
|---|---|
| `/v1/providers` | Providers and their capabilities |
| `/v1/instruments?provider=coinbase` | Symbols |
| `/v1/bars?instrument=&resolution=&start=&end=` | Up to 10,000 bars; optional `provider` |

Times are Unix seconds, `end` excluded. `MARKETLIB_ADDR` and `MARKETLIB_DATA` set the address and cache folder. Only one process should use a cache folder.

## Adding a provider
Implement the `Adapter` trait in a new folder under `crates/marketlib-adapters/src`, then register it with `MarketEnv::builder(..).adapter(..)`.

## MarketLib
Ask for a time range. MarketLib reads what is cached, fetches only what is missing and returns one ordered series.

```python
import marketlib

env = marketlib.MarketEnv(cache_dir="./data")
bars = env.bars("BTC/USDT", start="2026-01-01", end="2026-02-01", resolution="1m")
df = bars.to_polars()  # end date is excluded
```

- Bars and trades (ticks)
- Pin a provider or set a fallback order
- Work offline from the cache
- Add data sources by writing an adapter

## MarketLab
Write a strategy, then run it on history.

```python
import marketlab as lab

class Breakout(lab.Strategy):
    def on_bar(self, ctx, bar):
        past = ctx.history(bar.instrument, 20)  # includes this bar
        if bar.close >= max(b.high for b in past):
            ctx.buy(lab.Market(bar.instrument, qty=1))

config = lab.Config(
    cache_dir="./data", instruments=["BTC/USDT"],
    start="2025-01-01", end="2026-01-01",
    resolution="1h", cash=10_000,
)
report = lab.run(Breakout(), config)
print(report.metrics())
```

The same strategy is meant to run later in paper and live modes.

## More
Pending work is listed in [TODO.md](TODO.md).

See [docs](docs/readme.md) for usage and [architecture](architecture/README.md) for design and roadmap.
