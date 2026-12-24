# Architecture

MarketLib retrieves, caches and replays market time series. MarketLab, built on top of it, tests and runs strategies.

**Status:** MarketLib core, storage and fake and Coinbase adapters are implemented. Other providers, Python bindings and MarketLab are not. Names may change.

## Principles
- Clean architecture: dependencies point inward, to `core`.
- Network, storage, clock and order execution sit behind traits.
- Efficiency matters: stream large data, benchmark before optimizing.
- Start small, leave room to extend.

## How it works
Solid lines exist today. Dashed lines are planned.

```mermaid
flowchart TB
    subgraph users["Users of the library"]
        code["Your Rust code"]
        server["marketlib-server (HTTP)"]
        python["Python"]
        lab["MarketLab: strategies"]
    end

    subgraph core["marketlib-core"]
        env["MarketEnv"]
        check{"Is the range cached?"}
        fetch["Fetch only the gaps<br/>(pacing, retries)"]
        result["Read series,<br/>build bars if needed"]
    end

    subgraph storage["marketlib-storage"]
        store[("Parquet data<br/>SQLite coverage index")]
    end

    subgraph adapters["marketlib-adapters"]
        coinbase["Coinbase"]
        fake["Fake (synthetic)"]
        more["More providers"]
    end

    exchange(["Coinbase Exchange API"])

    code --> env
    server --> env
    python -.-> env
    lab -.-> env

    env -->|"bars, trades, watch"| check
    check -->|yes| result
    check -->|no| fetch
    fetch -->|"Adapter trait"| coinbase
    fetch --> fake
    fetch -.-> more
    coinbase <--> exchange
    fetch -->|"Store trait: write"| store
    fetch --> result
    store -->|"coverage"| check
    store -->|"read"| result
    result -->|"time-ordered chunks"| env

    classDef planned stroke-dasharray: 5 5
    class python,lab,more planned
```

- Results return through `MarketEnv` to the caller.
- `watch` repeats this flow as new data becomes due, which also fills gaps.
- The server currently exposes bars, providers and instruments.

## Layout
A Cargo workspace:

| Crate | Contents | Depends on |
|---|---|---|
| `marketlib-core` | Domain types, `Adapter` and `Store` traits, `MarketEnv` | none of ours |
| `marketlib-adapters` | Exchange and vendor APIs, custom crawlers | core |
| `marketlib-storage` | Memory cache and disk store | core |
| `marketlib-python` | Python bindings (PyO3, maturin) | the three above |
| `apps/marketlib-server` | Read-only HTTP API (an app, not part of the library) | MarketLib |
| `marketlab` | Strategy engine | MarketLib |
| `marketlab-python` | Python bindings | marketlab |

`core` does no network or disk I/O of its own.

## MarketLib

### Data
- `Trade` (tick) and `Bar` (OHLCV) are separate types. Quotes come later.
- Timestamps are UTC integers; prices and quantities are fixed-point.
- Ranges include the start and exclude the end.

### MarketEnv API
| Call | Purpose |
|---|---|
| `bars(query)` | Stream bars |
| `trades(query)` | Stream trades |
| `providers()` | Adapters and their capabilities |
| `instruments(provider)` | Available symbols |
| `prefetch(query)` | Download ahead of time |
| `coverage(query)` | What is stored and what is missing |
| `invalidate(query)` | Drop cached data |
| `watch(query)` | Fetch, cache and stream data in real time |

A query holds instrument, range, resolution (bars), provider choice (pinned or fallback order) and cache policy (default, offline, refresh).

### Read path
1. Check which parts of the range have already been fetched.
2. Fetch only the missing parts.
3. Store them and return one time-ordered stream.

Bars come from native bars first, then finer bars, then trades. Results say whether they were native or built. Finer data is never invented from coarser.

### Watching
- Rate-limited polling for now. WebSocket support is planned with the first provider that needs it.
- Gaps are filled on start and reconnect through the read path.
- Only closed bars are stored as final; trades are written in batches.
- Planned: consumers in one process share a connection for the same data.
- A background collector can use `watch` to record around the clock.

### Adapters
Each declares its symbols, resolutions, history depth and rate limits. Retry and throttling logic is shared.

### Storage
- Series in Parquet, partitioned by provider, instrument and time.
- Fetched ranges indexed in SQLite, so empty periods are not fetched again.
- Planned: memory cache on top (`MemoryStore` exists as a standalone store).
- One process at a time may use a cache directory.
- Data from different providers is never mixed within a stored series.

## Extension
New features should plug in without changing existing code where possible.

| To add | Extend through |
|---|---|
| Data source or crawler | `Adapter` trait |
| Storage backend | `Store` trait |
| Fees, slippage, fills | Model traits |
| Broker or exchange execution | Execution trait |

- Capabilities are declared, so an adapter implements only what its source offers.
- Public enums and option structs are marked `#[non_exhaustive]`.
- A new data type (such as quotes) gets its own type and query, reusing the read path.
- Add a trait only where a second implementation is expected.

## MarketLab

Gets all data through `MarketEnv`. MarketLib knows nothing about it.

### API
- Run: `run(strategy, config)`, later `sweep(strategy, grid, config)`.
- Strategy callbacks: `on_start`, `on_bar`, `on_trade`, `on_fill`, `on_order`, `on_end`.
- Context: `now`, `history`, `buy`, `sell`, `cancel`, `portfolio`.
- Report: `metrics`, `trades`, `equity_curve`.

### Rules
- Strategies read data only through the context, which never exposes the future.
- A bar is visible only after it closes. An order fills no earlier than the next event.
- Orders are asynchronous: placing one returns an ID; updates arrive through callbacks.
- Fee, slippage and fill models are traits.

### Modes
The same strategy code runs in all three. Data source, clock and execution are swappable.

| Mode | Events | Clock | Fills |
|---|---|---|---|
| Backtest | Stored history | Virtual | Simulated |
| Paper | Live market | Real | Simulated |
| Live | Live market | Real | Broker or exchange |

Live use also needs warm-up from history, reconnect and backfill (late data flagged), saved state, position limits and a kill switch.

## Python
- Data passes as Apache Arrow.
- Blocking API first; the global lock is released during heavy Rust work.
- Strategies can be written in Python (convenient) or Rust (fast, for sweeps and ticks).

## Roadmap
1. MarketLib: core types, storage, one real and one fake adapter, then `watch` and gap filling.
2. Python bindings for MarketLib.
3. MarketLab backtesting, then its Python bindings.
4. Paper trading (using `watch`), then live trading.

## Open questions
- First data source (proposed: a large crypto exchange).
- Whether a web interface is wanted.
- How other processes read the cache while the collector writes.
