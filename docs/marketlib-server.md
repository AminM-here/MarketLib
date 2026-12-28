# Marketlib-Server
A read-only HTTP API over MarketLib.

- [Run](#run)
- [Routes](#routes)
- [Example](#example)
- [Errors](#errors)
- [Security](#security)

## Run
```sh
cargo run -p marketlib-server
```
It loads Coinbase, Nobitex, Wallex and Bitpin, in that fallback order.

| Variable | Default | Meaning |
|---|---|---|
| `MARKETLIB_ADDR` | `127.0.0.1:8080` | Listen address |
| `MARKETLIB_DATA` | `data` | Cache folder |
| `MARKETLIB_FAKE` | unset | `1` serves only synthetic data, offline |

## Routes
| Route | Returns |
|---|---|
| `GET /v1/providers` | Providers and their capabilities |
| `GET /v1/instruments?provider=coinbase` | Symbols |
| `GET /v1/bars?instrument=&resolution=&start=&end=` | Bars; optional `provider` |

- `resolution`: `1m`, `5m`, `15m`, `30m`, `1h`, `4h`, `6h` or `1d` (or the same in seconds).
- `start`, `end`: Unix seconds; `end` is excluded.
- A request may cover at most 10,000 bars and five years.

## Example
```sh
curl 'http://127.0.0.1:8080/v1/bars?instrument=BTC/USD&resolution=1h&start=1760000000&end=1760086400'
```
The response has this shape. Prices are strings, so precision is kept.
```json
{"provider":"coinbase","bars":[{"time":1760000400,"open":"…","high":"…","low":"…","close":"…","volume":"…"}]}
```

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
