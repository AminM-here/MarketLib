# Architecture

MarketLib gives applications one way to get market data, whichever provider it comes from, and keeps what it fetches so it is not fetched twice.

## Summary diagram

```mermaid
flowchart LR
    app["Your Rust code"] --> env
    script["Python code"] --> python["Python bindings"] --> env
    client["HTTP client"] --> server["Server"] --> env

    env["MarketEnv<br/>(core)"]
    env <--> store[("Storage<br/>local cache")]
    env <--> adapters["Adapters"]
    adapters <--> providers(["Data providers"])
```

## Parts
| Part | Responsibility |
|---|---|
| Core | The public API, `MarketEnv`, and the shared data types |
| Adapters | Translate each provider into those types |
| Storage | Keeps fetched and recorded data |
| Server | Offers read-only access over HTTP |
| Python bindings | Offer the API to Python |

## How data flows
- **History:** `MarketEnv` reads the cache, fetches only what is missing and returns one series in time order.
- **Live:** providers' events pass through `MarketEnv` to the caller, and can be recorded on the way.
- **Order books:** they come straight from the provider.

## Principles
- Everything depends on the core; the core depends on no other part.
- Providers and storage can be replaced or added without changing how callers ask for data.
- Missing data is reported, never invented.
- Measure before optimizing.

## Out of scope
Analysing data, testing strategies and placing orders belong to applications built on MarketLib.
