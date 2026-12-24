# Architecture

MarketLib retrieves, caches and replays market time series. MarketLab, built on top of it, tests and runs strategies.

**Status:** design only. Names and signatures may change.

## Principles
- Clean architecture: dependencies point inward, to `core`.
- Network, storage, clock and order execution sit behind traits.
- Efficiency matters: stream large data, benchmark before optimizing.
- Start small, leave room to extend.

## Layout
A Cargo workspace:

| Crate | Contents | Depends on |
|---|---|---|
| `marketlib-core` | Domain types, `Adapter` and `Store` traits, `MarketEnv` | none of ours |
| `marketlib-adapters` | Exchange and vendor APIs, custom crawlers | core |
| `marketlib-storage` | Memory cache and disk store | core |
| `marketlib-python` | Python bindings (PyO3, maturin) | the three above |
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
| `instruments(filter)` | Available symbols |
| `prefetch(query)` | Download ahead of time |
| `coverage(query)` | What is stored and what is missing |
| `invalidate(query)` | Drop cached data |
| `subscribe(query)` | Live events (added with paper trading) |

A query holds instrument, range, resolution (bars), provider choice (pinned or fallback order) and cache policy (default, offline, refresh).

### Read path
1. Check which parts of the range have already been fetched.
2. Fetch only the missing parts.
3. Store them and return one time-ordered stream.

Bars come from native bars first, then finer bars, then trades. Results say whether they were native or built. Finer data is never invented from coarser.

### Adapters
Each declares its symbols, resolutions, history depth and rate limits. Retry and throttling logic is shared.

### Storage
- Series in Parquet, partitioned by provider, instrument and time.
- Fetched ranges indexed in SQLite, so empty periods are not fetched again.
- Memory cache on top.
- Data from different providers is never mixed within a stored series.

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
1. MarketLib: core types, storage, one real and one fake adapter.
2. Python bindings for MarketLib.
3. MarketLab backtesting, then its Python bindings.
4. Paper trading, then live trading.

## Open questions
- First data source (proposed: a large crypto exchange).
- Whether a web interface is wanted.
