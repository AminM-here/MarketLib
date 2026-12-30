# MarketLib in Python

Use MarketLib from Python. History comes back as `pyarrow.Table`, live data as dictionaries.

- [Install](#install)
- [Quick start](#quick-start)
- [History](#history)
- [Live data and order books](#live-data-and-order-books)
- [Errors](#errors)

## Install
You need Python 3.9 or newer, a Rust toolchain and a C compiler. In a virtual environment:

```sh
git clone -b development https://github.com/AminM-here/MarketLib
pip install ./MarketLib/crates/marketlib-python
```

To work on the bindings:

```sh
cd MarketLib/crates/marketlib-python
pip install maturin pytest pandas pyarrow
maturin develop
pytest
```

## Quick start
This uses synthetic data, so it works offline.

```python
import marketlib

with marketlib.MarketEnv("./data", providers=["fake"]) as env:
    table = env.bars("FAKE/USD", 0, 300, "1m")
    print(table.to_pandas())
```

For real data, choose from `coinbase`, `nobitex`, `wallex`, `bitpin`, `ramzinex` and `abantether`. Without `providers`, all six load in that fallback order.

```python
env = marketlib.MarketEnv("./data", providers=["coinbase"])
table = env.bars("BTC/USD", "2026-01-01", "2026-01-02", "1h")
```

- Times are Unix seconds (int or float), `datetime` objects or ISO 8601 text; without a zone they are UTC.
- The start is included and the end is not.
- Prices and quantities are exact decimals. `time` is UTC with nanoseconds.
- One `MarketEnv` at a time may use a cache folder; `close()` releases it.

Tokens are optional; see [API tokens](marketlib.md#api-tokens).

## History
| Call | Returns |
|---|---|
| `bars(instrument, start, end, resolution="1m")` | Table |
| `trades(instrument, start, end)` | Table |
| `iter_bars(...)`, `iter_trades(...)` | Tables, one chunk at a time, for large ranges |
| `watch_bars(instrument, since, resolution="1m")` | Endless iterator of tables |
| `watch_trades(instrument, since)` | Endless iterator of tables |
| `prefetch(instrument, start, end, resolution=None)` | Downloads into the cache |
| `coverage(instrument, start, end, resolution=None)` | Covered and missing ranges |
| `invalidate(instrument, start, end, resolution=None)` | Drops cached data |

- `bars` and `trades` accept `provider=` (a name or a list) and `cache=` (`"default"`, `"offline"`, `"refresh"`).
- Without a `resolution`, the last three calls act on trades.
- The table's schema metadata holds `provider` and `source` (`native` or `built`).
- After a temporary error, a `watch` iterator raises `TransientError`; call `next` again to continue.

## Live data and order books
| Call | Returns |
|---|---|
| `providers()` | What each provider offers |
| `instruments(provider)` | Symbols |
| `instrument_info(provider, instrument)` | Price and quantity steps, minimums, trading status |
| `order_book(provider, instrument, depth=10)` | Dict with `bids` and `asks` as `(price, quantity)` |
| `subscribe(provider, instruments, channels=["trades"], buffer=10000, record=None)` | Iterator of events |
| `live_book(provider, instrument, depth=10)` | Object with `snapshot()`, `wait(timeout)`, `close()` |
| `health(provider)` | Feed statistics |
| `recorded(provider, instrument, start, end)` | Iterator of pages of events |

```python
with marketlib.MarketEnv("./data", providers=["coinbase"]) as env:
    print(env.order_book("coinbase", "BTC/USD", depth=5)["bids"][0])

    with env.subscribe("coinbase", ["BTC/USD"], ["trades", "quotes"]) as events:
        for event in events:
            print(event["type"], event)
            break
```

- Channels are `trades`, `quotes` and `book`. `record` is how many seconds to keep events.
- Every event has `type`, `provider`, `instrument`, `exchange_time`, `received` and `sequence`.
- A `gap` event has `reason` (`disconnected`, `missed`, `dropped`) and `count`.
- Live events work with `coinbase` and `fake`; order books work with all providers except `abantether`.
- Close a subscription from the thread that reads it.

## Errors
All library errors derive from `marketlib.MarketLibError`: `TransientError`, `ProviderError`, `StorageError`, `UnknownInstrumentError`, `NoProviderError`, `UnavailableError` and `NotCachedError`. Bad input raises `ValueError`.

The real providers have not been verified against their live APIs.
