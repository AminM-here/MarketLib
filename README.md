# MarketLib

A Rust library to retrieve, cache and stream market time series.

Ask for a time range and MarketLib returns one ordered series: it reads what is cached and fetches only what is missing.

> This is the `development` branch, ahead of the `v0.1.0` release. No provider has been verified against its live API, and APIs may change.

## Features
- Bars and trades, with coarser bars built from finer data
- Provider fallback, offline queries and `watch` for new data
- Order books, live events and recording
- A read-only HTTP server
- Python bindings

## Quick start
You need a recent Rust toolchain, Git and a C compiler.

```sh
git clone -b development https://github.com/AminM-here/MarketLib
cd MarketLib
cargo test
cargo run -p marketlib-storage --example quickstart   # synthetic data
```

## Providers
All use public data, so no API key is needed. [Tokens](docs/marketlib.md#api-tokens) are optional.

| Provider | Instruments | Trade history | Order book | Live events |
|---|---|---|---|---|
| Coinbase | `BTC/USD` | Yes | Yes | Yes |
| Nobitex | `BTC/IRT`, `BTC/USDT` | Latest only | Yes | No |
| Wallex | `BTC/IRT`, `BTC/USDT` | Latest only | Yes | No |
| Bitpin | `BTC/IRT`, `BTC/USDT` | Latest only | Yes | No |
| Ramzinex | `BTC/IRT`, `BTC/USDT` | Latest only | Yes | No |
| Aban Tether | `USDT/IRT` | No (hourly bars only) | No | No |
| Fake (synthetic) | `FAKE/USD` | Yes | Yes | Yes |

`IRT` prices are in Toman.

## Documentation
- [Using the library](docs/marketlib.md)
- [Python](docs/python-binding.md)
- [HTTP server](docs/marketlib-server.md)
- [Architecture](docs/architecture.md)
- [Adding a provider](docs/adding-a-provider.md)
- [Benchmarks](BENCHMARKS.md)
- [Changelog](CHANGELOG.md)

## Contributing
Releases are on `main`; new work happens on `development`.
