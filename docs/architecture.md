# Architecture

How MarketLib is built.

- [Summary diagram](#summary-diagram)
- [Principles](#principles)
- [Layout](#layout)
- [Data and read path](#data-and-read-path)
- [Live data](#live-data)
- [Adapters](#adapters)
- [Storage](#storage)
- [Server](#server)
- [Extending](#extending)
- [Planned](#planned)

## Summary diagram
```mermaid
flowchart LR
    app["Your code"] --> env
    client["HTTP client"] --> server["marketlib-server"] --> env

    env["MarketEnv<br/>(marketlib-core)"]
    env <--> store[("marketlib-storage<br/>Parquet + SQLite")]
    env <--> adapters["marketlib-adapters"]
    adapters <--> exchanges(["Coinbase, Nobitex,<br/>Wallex, Bitpin"])
```

| Part | Responsibility |
|---|---|
| `marketlib-core` | Types, traits and `MarketEnv`, the public API |
| `marketlib-storage` | Caching series and recorded events |
| `marketlib-adapters` | Talking to data providers |
| `marketlib-server` | Read-only HTTP access |

For bars and trades, `MarketEnv` reads the cache, fetches only what is missing and returns one time-ordered series. Order books and live events come straight from the adapter.

## Principles
- Dependencies point inward, to `marketlib-core`.
- Network, storage and time sit behind traits.
- Stream large data, and benchmark before optimizing.
- Start small and leave room to extend.

## Layout
| Path | Contents | Depends on |
|---|---|---|
| `crates/marketlib-core` | Types, traits, `MarketEnv`; no network or disk I/O of its own | none of ours |
| `crates/marketlib-adapters` | Data providers | core |
| `crates/marketlib-storage` | Disk and memory stores | core |
| `apps/marketlib-server` | HTTP API | the three above |

## Data and read path
- `Trade` and `Bar` (OHLCV) are separate types. Order books and quotes are live data.
- Timestamps are UTC integers; prices and quantities are fixed-point.
- Ranges include the start and exclude the end.

For a bars or trades query, `MarketEnv`:

1. Checks which parts of the range have already been fetched.
2. Fetches only the missing parts.
3. Stores them and returns one time-ordered stream.

Bars come from native bars first, then finer bars, then trades. Results say whether they were native or built. Finer data is never invented from coarser.

`watch` repeats this as new data becomes due, filling gaps on the way. It polls, and retries with a short backoff after a temporary error.

## Live data
- An adapter's `stream` is one connection; `MarketEnv` reconnects and reports breaks as gap events.
- Delivery never waits: a slow consumer loses events and is told how many.
- Recording runs behind delivery in batches, so a crash loses the last moments.
- A live book is rebuilt from a new snapshot after any gap.
- Order placement is outside `MarketEnv`.

## Adapters
An adapter returns a whole range or fails; `Unavailable` marks history it does not offer.

Each declares native bar lengths, trade support, publish delay and request pacing. Temporary failures are retried in one place: per request by web adapters (honoring `Retry-After`), otherwise per fetch by `MarketEnv`.

## Storage
- Series are stored in Parquet by provider, instrument and time; providers are never mixed.
- A partition is split into parts with separate time ranges, so appends do not rewrite old data.
- Fetched ranges are indexed in SQLite, so empty periods are not fetched again. Recent empty periods are rechecked, in case data is published late.
- Recorded events are kept in SQLite.
- A lock file allows one store per cache directory.
- `MemoryStore` keeps everything in memory.

## Server
`marketlib-server` is an app that uses `MarketEnv`; the library knows nothing about it. Usage is described in [marketlib-server.md](marketlib-server.md).

## Extending
| To add | Extend through |
|---|---|
| Data source or crawler | `Adapter` trait |
| Storage backend | `Store` trait |
| Time source | `Clock` trait |

- An adapter implements only what its source offers.
- A new data type gets its own type and query, reusing the read path.
- Add a trait only where a second implementation is expected.

## Planned
- Live feeds and instrument rules for more providers.
- Shared connections between consumers, and backfill after a break.
- A memory cache over the disk store.
- Server routes for trades, order books and live data, then authentication and rate limits.
- A web price viewer.

Check providers' data terms before serving their data to others.
