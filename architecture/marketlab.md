# MarketLab

**Status:** planned.

Gets all data through `MarketEnv`. MarketLib knows nothing about it.

## API
- Run: `run(strategy, config)`, later `sweep(strategy, grid, config)`.
- Strategy callbacks: `on_start`, `on_bar`, `on_trade`, `on_fill`, `on_order`, `on_end`.
- Context: `now`, `history`, `buy`, `sell`, `cancel`, `portfolio`.
- Report: `metrics`, `trades`, `equity_curve`.

## Rules
- Strategies read data only through the context, which never exposes the future.
- A bar is visible only after it closes. An order fills no earlier than the next event.
- Orders are asynchronous: placing one returns an ID; updates arrive through callbacks.
- Fee, slippage and fill models are traits.

## Modes
The same strategy code runs in all three. Data source, clock and execution are swappable.

| Mode | Events | Clock | Fills |
|---|---|---|---|
| Backtest | Stored history | Virtual | Simulated |
| Paper | Live market | Real | Simulated |
| Live | Live market | Real | Broker or exchange |

Live use also needs warm-up from history, reconnect and backfill (late data flagged), saved state, position limits and a kill switch.
