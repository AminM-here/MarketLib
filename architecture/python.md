# Python

**Status:** planned. Built with PyO3 and maturin, as thin crates over the Rust libraries.

- Data passes as Apache Arrow.
- Blocking API first; the global lock is released during heavy Rust work.
- Strategies can be written in Python (convenient) or Rust (fast, for sweeps and ticks).
