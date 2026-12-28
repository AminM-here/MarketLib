//! Subscriptions, live books and recorded events.

use std::{sync::Arc, time::Duration};

use futures::{stream::BoxStream, StreamExt};
use marketlib_core as core;
use pyo3::prelude::*;
use tokio::sync::Mutex;

use crate::{convert, error, runtime};

type Shared<T> = Arc<Mutex<Option<T>>>;

fn shared<T>(value: T) -> Shared<T> {
    Arc::new(Mutex::new(Some(value)))
}

/// Iterator of live events. Close it, or leave its `with` block, to unsubscribe.
#[pyclass]
pub struct Subscription {
    events: Shared<core::Subscription>,
}

impl Subscription {
    pub fn new(events: core::Subscription) -> Self {
        Self {
            events: shared(events),
        }
    }
}

#[pymethods]
impl Subscription {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<PyObject>> {
        let events = self.events.clone();
        let next = runtime::wait(py, async move {
            match events.lock().await.as_mut() {
                Some(events) => events.next().await,
                None => None,
            }
        })?;
        match next {
            None => Ok(None),
            Some(Ok(event)) => convert::event(py, &event).map(Some),
            Some(Err(e)) => Err(error::convert(e)),
        }
    }

    /// Waits for a `next` running on another thread to return first.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        let events = self.events.clone();
        runtime::wait(py, async move {
            events.lock().await.take();
        })
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    #[pyo3(signature = (*_args))]
    fn __exit__(&self, py: Python<'_>, _args: &Bound<'_, pyo3::types::PyTuple>) -> PyResult<()> {
        self.close(py)
    }
}

/// A local order book. Close it, or leave its `with` block, to stop updates.
#[pyclass]
pub struct LiveBook {
    book: Shared<core::LiveBook>,
}

impl LiveBook {
    pub fn new(book: core::LiveBook) -> Self {
        Self { book: shared(book) }
    }
}

#[pymethods]
impl LiveBook {
    /// The top levels, or `None` while out of sync or closed.
    fn snapshot(&self, py: Python<'_>) -> PyResult<Option<PyObject>> {
        let book = self.book.clone();
        let snapshot = runtime::wait(py, async move {
            book.lock().await.as_ref().and_then(|b| b.snapshot())
        })?;
        snapshot.map(|s| convert::order_book(py, &s)).transpose()
    }

    /// Waits for a change. False on timeout, or once the feed has ended.
    #[pyo3(signature = (timeout = 10.0))]
    fn wait(&self, py: Python<'_>, timeout: f64) -> PyResult<bool> {
        let (book, limit): (_, Duration) = (self.book.clone(), convert::seconds(timeout)?);
        runtime::wait(py, async move {
            let mut book = book.lock().await;
            let Some(book) = book.as_mut() else { return false };
            tokio::time::timeout(limit, book.changed()).await.unwrap_or(false)
        })
    }

    fn close(&self, py: Python<'_>) -> PyResult<()> {
        let book = self.book.clone();
        runtime::wait(py, async move {
            book.lock().await.take();
        })
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    #[pyo3(signature = (*_args))]
    fn __exit__(&self, py: Python<'_>, _args: &Bound<'_, pyo3::types::PyTuple>) -> PyResult<()> {
        self.close(py)
    }
}

type Pages = BoxStream<'static, core::Result<Vec<core::Event>>>;

#[pyclass]
pub struct Recorded {
    pages: Arc<Mutex<Pages>>,
}

impl Recorded {
    pub fn new(pages: Pages) -> Self {
        Self {
            pages: Arc::new(Mutex::new(pages)),
        }
    }
}

#[pymethods]
impl Recorded {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<Vec<PyObject>>> {
        let pages = self.pages.clone();
        match runtime::wait(py, async move { pages.lock().await.next().await })? {
            None => Ok(None),
            Some(Ok(events)) => events
                .iter()
                .map(|e| convert::event(py, e))
                .collect::<PyResult<_>>()
                .map(Some),
            Some(Err(e)) => Err(error::convert(e)),
        }
    }
}
