# Benchmarks

> **Sandbox baseline** from a single-core virtual machine. It is not representative performance; compare only runs on the same machine.

## Context
| | |
|---|---|
| Date | 2026-12-26 |
| Commit | `3b0686c` |
| CPU | Intel Xeon @ 2.10 GHz, 1 vCPU |
| Memory | 3.9 GiB |
| Disk | Virtual disk, ext4 |
| OS | Ubuntu 24.04 |
| Rust | 1.97.1 |
| Command | `cargo bench`, run one suite or group at a time |

Data is synthetic and no network is used. Times are Criterion's middle estimate.

## Storage
| Case | Size | Time |
|---|---|---|
| Append one trade | day of 50,000 trades | 1.19 ms |
| Append one trade | day of 500,000 trades | 1.19 ms |
| Write a full day | 50,000 trades | 13.9 ms |
| Write a full day | 500,000 trades | 129 ms |
| Cached read, bars | 100 of 10,000 | 0.54 ms |
| Cached read, bars | 10,000 | 0.80 ms |
| Cached read, trades | one minute of a 500,000-trade day, written at once | 30.2 ms |
| Cached read, trades | the full day | 31.5 ms |

All figures are from one run on the commit above. The virtual machine may differ from the one used for earlier figures, so differences from them are not evidence of a code change.

## Aggregation
| Input | To 5m bars | To 1h bars |
|---|---|---|
| 10,000 one-minute bars | 65 µs | 65 µs |
| 500,000 trades | 2.61 ms | 2.61 ms |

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
| 2026-12-26 | `3b0686c` | Reran all benchmarks on one commit | New baseline; not compared with earlier runs |
