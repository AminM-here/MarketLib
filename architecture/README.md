# Architecture

MarketLib retrieves, caches and streams market time series. MarketLab, planned on top of it, tests and runs strategies.

| Document | Contents | Status |
|---|---|---|
| [MarketLib](marketlib.md) | Data, API, read path, adapters, storage | Built, with fake, Coinbase, Nobitex, Wallex and Bitpin providers |
| [MarketLab](marketlab.md) | Strategy engine | Planned |
| [Server](server.md) | HTTP API and web interface | Basic API built |
| [Python](python.md) | Bindings | Planned |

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
        iran["Nobitex, Wallex, Bitpin"]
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
    fetch --> iran
    iran <--> iranapis(["Their public APIs"])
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

| Path | Contents | Depends on | Status |
|---|---|---|---|
| `crates/marketlib-core` | Types, traits, `MarketEnv`; no network or disk I/O of its own | none of ours | Built |
| `crates/marketlib-adapters` | Data providers | core | Built |
| `crates/marketlib-storage` | Disk and memory stores | core | Built |
| `apps/marketlib-server` | HTTP API | the three above | Built |
| `crates/marketlab` | Strategy engine | MarketLib | Planned |
| `marketlib-python`, `marketlab-python` | Python bindings | their Rust crates | Planned |

## Roadmap
Done: MarketLib core and storage, `watch`, fake, Coinbase, Nobitex, Wallex and Bitpin providers, basic server, benchmarks.

Planned, order still open:
- Faster storage writes and reads.
- MarketLab backtesting.
- Python bindings.
- Web viewer, more providers, WebSocket streaming.
- Paper trading, then live trading.
