# Benchmarks

> **Sandbox baseline** from a single-core virtual machine. It is not representative performance; compare only runs on the same machine.

## Context
| | |
|---|---|
| Date | 2026-12-25 |
| Commit | `bc18464` |
| CPU | Intel Xeon @ 2.10 GHz, 1 vCPU |
| Memory | 3.9 GiB |
| Disk | Virtual disk, ext4 |
| OS | Ubuntu 24.04 |
| Rust | 1.97.1 |
| Command | `cargo bench` |

Data is synthetic and no network is used. Times are Criterion's middle estimate.

## Storage
| Case | Size | Time |
|---|---|---|
| Append one trade | day of 50,000 trades | 1.56 ms |
| Append one trade | day of 500,000 trades | 1.60 ms |
| Write a full day | 50,000 trades | 15.5 ms |
| Write a full day | 500,000 trades | 140 ms |
| Cached read, bars | 100 of 10,000 | 0.53 ms |
| Cached read, bars | 10,000 | 0.83 ms |
| Cached read, trades | one minute of a 500,000-trade day, written at once | 30.4 ms |
| Cached read, trades | the full day | 33.9 ms |

Storage figures are from 2026-12-26, after the fix for issue #3; aggregation figures are from the first run.

## Aggregation
| Input | To 5m bars | To 1h bars |
|---|---|---|
| 10,000 one-minute bars | 98 µs | 89 µs |
| 500,000 trades | 4.70 ms | 4.76 ms |

## End to end
No data yet: cold query, warm query, gap fill, live append, server requests.

## Memory and disk use
No data yet.

## Known weak spot
A small read from a large part still loads the whole part.

## History
| Date | Commit | Change | Effect |
|---|---|---|---|
| 2026-12-25 | `bc18464` | First baseline | n/a |
| 2026-12-26 | this change | Appends write new parts (#3) | 500,000-trade day: 182 ms to 1.6 ms |
