# Marketlib-Server
A read-only HTTP API over MarketLib.

- [Run](#run)
- [Routes](#routes)
- [Examples](#examples)
- [Errors](#errors)
- [Security](#security)

## Run
```sh
cargo run -p marketlib-server
```
It loads Coinbase, Nobitex, Wallex, Bitpin, Ramzinex and Aban Tether, in that fallback order.

| Variable | Default | Meaning |
|---|---|---|
| `MARKETLIB_ADDR` | `127.0.0.1:8080` | Listen address |
| `MARKETLIB_DATA` | `data` | Cache folder |
| `MARKETLIB_FAKE` | unset | `1` serves only synthetic data, offline |

Provider tokens are read from the [environment variables](marketlib.md#api-tokens). Anyone who can reach the server then uses your rate limit.

## Routes
All routes are `GET`.

| Route | Returns | Parameters |
|---|---|---|
| `/v1/providers` | Providers and their capabilities | none |
| `/v1/instruments` | Symbols | `provider` |
| `/v1/instrument` | Price and quantity steps, minimums, trading status | `provider`, `instrument` |
| `/v1/bars` | Bars | `instrument`, `resolution`, `start`, `end`, optional `provider` |
| `/v1/trades` | Trades | `instrument`, `start`, `end`, optional `provider` |
| `/v1/orderbook` | Current order book | `provider`, `instrument`, optional `depth` (default 10) |
| `/v1/health` | Live feed state | `provider` |
| `/v1/live` (WebSocket) | Live events | `provider`, `instruments`, optional `channels` (default `trades`) |

- `start`, `end`: Unix seconds; `end` is excluded.
- `resolution`: `1m`, `5m`, `15m`, `30m`, `1h`, `4h`, `6h` or `1d` (or the same in seconds).
- `instruments` and `channels` are comma-separated; channels are `trades`, `quotes` and `book`.
- Prices and quantities are strings, so precision is kept.
- Order books work with every provider except `abantether`. Instrument rules and live events work with `coinbase` and `fake`.

### Limits
| What | Limit |
|---|---|
| Bars request | 10,000 bars and five years |
| Trades request | One hour and 100,000 trades |
| Order book depth | 500 (Bitpin returns at most 50) |
| Live clients | 20, each with up to 10 instruments and its own provider connection |

## Examples
```sh
curl 'http://127.0.0.1:8080/v1/bars?instrument=BTC/USD&resolution=1h&start=1760000000&end=1760086400'
curl 'http://127.0.0.1:8080/v1/orderbook?provider=nobitex&instrument=BTC/IRT&depth=5'
```
An order book lists `[price, quantity]`, best first:
```json
{"provider":"nobitex","instrument":"BTC/IRT","time_ms":1760000000000,"bids":[["…","…"]],"asks":[["…","…"]]}
```

Live events, with any WebSocket client such as [websocat](https://github.com/vi/websocat):
```sh
websocat 'ws://127.0.0.1:8080/v1/live?provider=coinbase&instruments=BTC/USD&channels=trades,quotes'
```
Each message is a JSON object with a `type`: `trade`, `quote`, `book_snapshot`, `book_update`, `gap` or `error`. After a `gap`, data may be missing.

## Errors
Errors from the data layer are returned as `{"error": "..."}`.

| Status | Meaning |
|---|---|
| 400 | Invalid request |
| 404 | Unknown instrument or provider, or data not available |
| 502 | Provider failure |
| 503 | Temporary failure; retry later |
| 500 | Internal error |

## Security
There is no authentication or rate limiting. Keep it on your own machine or a trusted network.
