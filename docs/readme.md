# Documentation

| Document | Contents |
|---|---|
| [MarketLib](marketlib.md) | Using the library from Rust |
| [Marketlib-Server](marketlib-server.md) | Running and calling the HTTP server |
| [MarketLab](marketlab.md) | Strategy testing (planned) |

Design is described in [architecture](../architecture/README.md), performance in [BENCHMARKS.md](../BENCHMARKS.md).

## Getting started
You need a recent Rust toolchain, Git and a C compiler. Releases are on `main`; new work happens on `development`.

```sh
git clone https://github.com/AminM-here/MarketLib
cd MarketLib
cargo test
cargo run -p marketlib-storage --example quickstart   # synthetic data
```
