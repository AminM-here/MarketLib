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
- `watch` polls; `subscribe` streams over WebSocket where an adapter supports it.
- Gaps are filled on start and after failures through the read path.
- Only closed bars are stored.
- After a temporary error it retries with a short backoff.
- Planned: consumers sharing one connection.

## Adapters
An adapter returns a whole range or fails; `Unavailable` marks history it does not offer.

Each declares native bar lengths, trade support, publish delay and request pacing. Temporary failures are retried in one place: per request by web adapters (honoring `Retry-After`), otherwise per fetch by `MarketEnv`.

## Storage
- Series in Parquet, partitioned by provider, instrument and time.
- Fetched ranges indexed in SQLite, so empty periods are not fetched again.
- Data from different providers is never mixed within a stored series.
- One process at a time may use a cache directory.
- `MemoryStore` is a standalone store. A memory cache over the disk store is planned.
- A partition is split into parts with separate time ranges, so appends do not rewrite old data; similar-sized parts are merged.
- A lock file allows one store per cache directory.
- Recent periods without data are not marked as fetched, so late publications are picked up.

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

## Live data
- An adapter's `stream` is one connection; `MarketEnv` reconnects and reports breaks as gap events.
- Delivery never waits: a slow consumer loses events and is told how many.
- Recording runs behind delivery in batches, so a crash loses the last moments. Events are kept in SQLite.
- A live book is rebuilt from a new snapshot after any gap.
- Replay speed and the virtual clock belong to MarketLab. Order placement is outside `MarketEnv`.
- Not yet: connections shared between consumers, backfill after a break, live routes on the server, coverage of recordings (gaps appear as events).
