# MarketLib

A Rust library to retrieve, cache and replay market time series, usable from Python. **MarketLab**, built on it, backtests and runs strategies.

> **Status:** design stage. Nothing is implemented yet; the examples show the intended usage and may change.

## MarketLib
Ask for a time range. MarketLib reads what is cached, fetches only what is missing and returns one ordered series.

```python
import marketlib

env = marketlib.MarketEnv(cache_dir="./data")
bars = env.bars("BTC/USDT", start="2026-01-01", end="2026-02-01", resolution="1m")
df = bars.to_polars()  # end date is excluded
```

- Bars and trades (ticks)
- Pin a provider or set a fallback order
- Work offline from the cache
- Add data sources by writing an adapter

## MarketLab
Write a strategy, then run it on history.

```python
import marketlab as lab

class Breakout(lab.Strategy):
    def on_bar(self, ctx, bar):
        past = ctx.history(bar.instrument, 20)  # includes this bar
        if bar.close >= max(b.high for b in past):
            ctx.buy(lab.Market(bar.instrument, qty=1))

config = lab.Config(
    cache_dir="./data", instruments=["BTC/USDT"],
    start="2025-01-01", end="2026-01-01",
    resolution="1h", cash=10_000,
)
report = lab.run(Breakout(), config)
print(report.metrics())
```

The same strategy is meant to run later in paper and live modes.

## More
See [ARCHITECTURE.md](ARCHITECTURE.md) for design and roadmap.
