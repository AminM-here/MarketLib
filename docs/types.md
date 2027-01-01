# Data types

MarketLib is organized by **data type**, not by source. An adapter supplies the types its source offers.

## Shared rules
- Times are UTC, with nanosecond precision.
- Prices and quantities are exact decimals (12 places). `IRT` means Toman.
- Missing data is reported, never invented.

## Current

| Type | Fields | Cached | Adapters |
|---|---|---|---|
| Bar | `time` (opening), `open`, `high`, `low`, `close`, `volume` | Yes | All |
| Trade | `time`, `price`, `quantity`, `id` | Yes | All except `abantether` |
| Order book | `time`, `bids`, `asks`, `sequence` | No | All except `abantether` |
| Instrument rules | `instrument`, `price_step`, `quantity_step`, `min_quantity`, `min_notional`, `trading` | No | `coinbase`, `fake` |
| Live event | `provider`, `instrument`, `exchange_time`, `received`, `sequence`, `data` | If recording is on | `coinbase`, `fake` |

- A live event's `data` is a trade, quote, book snapshot, book update or gap.
- Several adapters list only their latest trades.

## Proposed
Not implemented. Fields are a starting point for discussion.

| Type | Possible fields | Sources |
|---|---|---|
| Document | `source`, `id`, `published`, `received`, `edited`, `title`, `text`, `url` | News, social media |
| Listing | `source`, `id`, `received`, `title`, `price`, `currency`, `location`, `status` | Classified ads |
| Metric | `source`, `subject`, `name`, `time`, `value` | Bittensor subnets and others |
| WorldEvent | `id`, `title`, `occurred`, `first_seen`, `tags` | Derived by grouping documents |

A **WorldEvent** is something that happened in the world, reported by any number of documents. It is not the live event above.
- It is derived: a separate library decides the grouping, and MarketLib stores it.
- A link table joins documents to events, with `method`, `version`, `confidence` and `linked_at`. Documents stay unchanged, and groups can be merged or split.
- Keep `linked_at`, so backtests do not use groupings made later.

Prediction markets such as Polymarket should reuse bars, trades and order books, once markets and outcomes can be named.

## Adding a type
1. Have a real use and a first source.
2. Give it its own model, adapter trait, storage and entry point.
3. Share only common plumbing: HTTP, tokens, rate limits, retries, errors.
4. Keep analysis, such as sentiment scoring, outside MarketLib.

## Open questions
- Should edited or deleted documents keep their history?
- How long may each source's content be stored under its terms?
- Does MarketLib keep its name once it holds more than market data?
