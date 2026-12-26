# MarketLib

## Data
- `Trade` (tick) and `Bar` (OHLCV) are separate types. Quotes come later.
- Timestamps are UTC integers; prices and quantities are fixed-point.
- Ranges include the start and exclude the end.

## MarketEnv API
| Call | Purpose |
|---|---|
| `bars(query)` | Stream bars |
| `trades(query)` | Stream trades |
| `providers()` | Adapters and their capabilities |
| `instruments(provider)` | Available symbols |
| `prefetch(query)` | Download ahead of time |
| `coverage(query)` | What is stored and what is missing |
| `invalidate(query)` | Drop cached data |
| `watch(query)` | Fetch, cache and stream data in real time |

A query holds instrument, range, resolution (bars), provider choice (any, or a preferred order) and cache policy (default, offline, refresh).

## Read path
1. Check which parts of the range have already been fetched.
2. Fetch only the missing parts.
3. Store them and return one time-ordered stream.

Bars come from native bars first, then finer bars, then trades. Results say whether they were native or built. Finer data is never invented from coarser.

## Watching
- Rate-limited polling. WebSocket streaming is planned.
- Gaps are filled on start and after failures through the read path.
- Only closed bars are stored.
- Planned: batched trade writes, and consumers sharing one connection.

## Adapters
An adapter returns a whole range or fails; `Unavailable` marks history it does not offer.

Each declares native bar lengths, trade support, publish delay and request pacing. `MarketEnv` retries temporary failures; an adapter that paginates, such as Coinbase, also paces and retries each request.

## Storage
- Series in Parquet, partitioned by provider, instrument and time.
- Fetched ranges indexed in SQLite, so empty periods are not fetched again.
- Data from different providers is never mixed within a stored series.
- One process at a time may use a cache directory.
- `MemoryStore` is a standalone store. A memory cache over the disk store is planned.
- Known limit: a write rewrites its whole partition ([issue #3](https://github.com/AminM-here/MarketLib/issues/3)).

## Extension
| To add | Extend through |
|---|---|
| Data source or crawler | `Adapter` trait |
| Storage backend | `Store` trait |
| Time source | `Clock` trait |

- An adapter implements only what its source offers.
- Public enums and option structs are marked `#[non_exhaustive]`.
- A new data type (such as quotes) gets its own type and query, reusing the read path.
- Add a trait only where a second implementation is expected.

## Planned API
**Not implemented.** These calls are proposals, and names and signatures may change.

| Call | Purpose |
|---|---|
| `env.instrument(&provider, instrument)` | Tick size, lot size, minimum order, trading status |
| `env.subscribe(&provider, instruments, channels)` | Live trades, quotes and book updates |
| `env.order_book(&provider, instrument, depth)` | Current order book, one request |
| `env.live_book(&provider, instrument, depth)` | Local order book kept in sync with the stream |
| `env.health(&provider)` | Connection state, lag, gaps, dropped events |
| `env.recorded(query)` | Recorded events in their original order |

- These calls name one provider (for `recorded`, inside the query) with no fallback, since books and sequence numbers belong to one exchange.
- `subscribe` delivers events before they are written to disk. It reports disconnects, missed sequence numbers and dropped events in the stream. Dropping the stream unsubscribes.
- Recording is an option on `subscribe`, with a retention limit.
- `env.providers()` will also list each provider's live channels and book depth.
- `env.coverage(query)` will also show gaps in recordings.
- `watch` remains the simple way to follow closed bars and stored trades.
- Replay speed and the virtual clock belong to MarketLab. Order placement, balances and positions are outside `MarketEnv`.
