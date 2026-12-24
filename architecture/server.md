# Server

`apps/marketlib-server` is an app that uses `MarketEnv`. The library knows nothing about it.

## Today
- Read-only routes for providers, instruments and bars (see the [README](../README.md#server)).
- At most 10,000 bars per request; prices are sent as strings.
- No authentication, so it listens on the local machine by default.

## Planned
- Trades and a WebSocket `watch` route.
- One shared fetch for clients asking for the same data (belongs in the library).
- Authentication and rate limits before any public use.

## Web interface (proposed)
1. A candle chart viewer on `/v1/bars`.
2. Backtests through MarketLab: built-in strategies only, run as background jobs.

Dependencies stay one-way: page, server, MarketLab, MarketLib.

## Open question
Check providers' data terms before serving their data to others.
