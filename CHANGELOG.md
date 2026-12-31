# Changelog

Notable changes to MarketLib. Versions before 1.0 may break APIs.

## 0.2.0 - 2026-12-30

### Added
- Python bindings.
- Ramzinex provider: candles, latest trades and order book.
- Aban Tether provider: hourly USDT/IRT candles.
- Optional API tokens for Nobitex, Wallex, Bitpin, Ramzinex and Aban Tether.
- Server routes for trades, order books, instrument rules, feed health and live events (WebSocket).

### Changed
- The server and Python load Ramzinex and Aban Tether by default.
- `/v1/providers` also lists live channels.
- Design notes and guides moved into `docs/`.

### Fixed
- Bitpin: bars come from its candle endpoint instead of only the latest trades.
- Bitpin: the requested order book depth is passed on, and requests are paced within its limits.

No provider has been verified against its live API.

## 0.1.0 - 2026-12-26
First release.

- Cached bars and trades that fetch only what is missing, and `watch`.
- Coinbase, Nobitex, Wallex, Bitpin and synthetic providers.
- Order books, live events and recording.
- A read-only HTTP server for providers, instruments and bars.

No provider had been verified against its live API.
