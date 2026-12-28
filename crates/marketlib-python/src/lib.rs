//! The `marketlib` Python package.

// Python keyword arguments map to function parameters.
#![allow(clippy::too_many_arguments)]

mod convert;
mod env;
mod error;
mod live;
mod runtime;

use pyo3::prelude::*;

#[pymodule]
fn _marketlib(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<env::MarketEnv>()?;
    m.add_class::<env::Tables>()?;
    m.add_class::<live::Subscription>()?;
    m.add_class::<live::LiveBook>()?;
    m.add_class::<live::Recorded>()?;
    error::register(m)
}
