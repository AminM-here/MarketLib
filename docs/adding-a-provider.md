# Adding a provider

A provider is an adapter: it turns one data source into MarketLib's types.

- [Files](#files)
- [Adapter](#adapter)
- [Rules](#rules)
- [Register it](#register-it)
- [Test it](#test-it)

## Files
Each provider has a folder, `crates/marketlib-adapters/src/<name>/`. Code shared between providers is in `src/common/`.

## Adapter
Implement `Adapter`. Only `id`, `capabilities` and `instruments` are required; add the methods your source supports.

```rust
use async_trait::async_trait;
use marketlib_core::{
    Adapter, Bar, Capabilities, Instrument, ProviderId, Resolution, Result, TimeRange,
};

pub struct Example;

#[async_trait]
impl Adapter for Example {
    fn id(&self) -> ProviderId {
        ProviderId::new("example")
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.bars = vec![Resolution::MINUTE]; // native lengths only
        caps
    }

    async fn instruments(&self) -> Result<Vec<Instrument>> {
        Ok(vec![Instrument::new("BTC/USD")?])
    }

    async fn fetch_bars(
        &self,
        _instrument: &Instrument,
        _resolution: Resolution,
        _range: TimeRange,
    ) -> Result<Vec<Bar>> {
        Ok(Vec::new()) // request, parse and return the whole range
    }
}
```

| Method | Capability to set |
|---|---|
| `fetch_bars` | `bars` |
| `fetch_trades` | `trades` |
| `order_book` | `book_depth`, if limited |
| `stream` | `channels` |
| `instrument` | none |

## Rules
**Completeness.** What a fetch returns is cached as the whole range.
- Return everything in the range, following pagination, or fail.
- If the source only lists recent data that does not reach the start of the range, return `Error::Unavailable`.
- A range includes its start and not its end.

**Values.**
- Timestamps are UTC. A bar's time is its opening time and must be a multiple of the resolution.
- Do not declare a resolution whose candles are not aligned to UTC; MarketLib builds it from finer ones.
- Parse numbers as exact decimals (`common::decimal`), never through floats.
- `IRT` prices are in Toman. Convert if the source uses Rial.

**Errors.**
- `UnknownInstrument`: the source does not have the symbol.
- `Transient`: worth retrying, such as timeouts and rate limits.
- `Provider`: anything else from the source, including an unexpected response.

**Good behavior.**
- Use `common::http`, which paces and retries requests, and set `retries_requests`.
- Set `publish_delay` to how late the source publishes data.
- A live `stream` must end or fail when the connection breaks, and report skipped messages as a gap.

**Tokens.** Apply them with `Http::authorize`. Never put a token, or a response body that may contain one, in a log or an error.

## Register it
1. `crates/marketlib-adapters`: add the module to `src/lib.rs` and a feature to `Cargo.toml`. Add the feature to the `cfg` lines in `src/common/` for the helpers you use.
2. `apps/marketlib-server/src/main.rs`: register the adapter. The order is the fallback order.
3. `crates/marketlib-python/src/env.rs`: add it to the name list and the default providers.
4. Update the provider tables in `README.md` and `docs/`, and add a line to `CHANGELOG.md`.

## Test it
- Test against a local server that returns sample responses; see `crates/marketlib-adapters/tests/`.
- Cover units, time alignment, unknown symbols and incomplete history.
- Build with only your feature: `cargo clippy -p marketlib-adapters --no-default-features --features <name>`.
- Passing tests only show that the adapter matches your samples. Check it against the real source too.
