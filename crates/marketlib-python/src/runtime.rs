//! Blocking calls into async code.

use std::{future::Future, sync::OnceLock, time::Duration};

use pyo3::{exceptions::PyRuntimeError, prelude::*};
use tokio::runtime::Runtime;

pub fn runtime() -> PyResult<&'static Runtime> {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    let built = Runtime::new().map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
    Ok(RUNTIME.get_or_init(|| built))
}

/// Runs a future without holding the interpreter lock, checking for Ctrl+C.
pub fn wait<F>(py: Python<'_>, future: F) -> PyResult<F::Output>
where
    F: Future + Send,
    F::Output: Send,
{
    let runtime = runtime()?;
    let mut future = Box::pin(future);
    loop {
        let step = py.allow_threads(|| {
            runtime.block_on(async { tokio::time::timeout(Duration::from_millis(100), &mut future).await })
        });
        if let Ok(output) = step {
            return Ok(output);
        }
        py.check_signals()?;
    }
}
