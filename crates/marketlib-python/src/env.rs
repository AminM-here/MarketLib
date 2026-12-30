//! `MarketEnv` and the iterator over tables.

use std::sync::{Arc, Mutex};

use futures::{StreamExt, TryStreamExt};
use marketlib_adapters::{
    abantether::AbanTether, bitpin::Bitpin, coinbase::Coinbase, fake::FakeAdapter, nobitex::Nobitex,
    ramzinex::Ramzinex, wallex::Wallex,
};
use marketlib_core as core;
use marketlib_core::{BarQuery, Channel, DataKind, ProviderId, Query, Request, TradeQuery};
use marketlib_storage::ParquetStore;
use pyo3::{
    exceptions::{PyRuntimeError, PyValueError},
    prelude::*,
    types::PyDict,
};

use crate::{convert, error, live, runtime};

#[pyclass]
pub struct MarketEnv {
    /// Empty once closed.
    inner: Mutex<Option<core::MarketEnv>>,
}

/// Yields one `pyarrow.Table` per chunk.
#[pyclass]
pub struct Tables {
    kind: DataKind,
    stream: Arc<tokio::sync::Mutex<core::ChunkStream>>,
}

#[pymethods]
impl Tables {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<PyObject>> {
        let stream = self.stream.clone();
        let next = runtime::wait(py, async move {
            let mut stream = stream.lock().await;
            // Chunks without records are not handed out.
            loop {
                match stream.next().await {
                    Some(Ok(chunk)) if chunk.records.is_empty() => continue,
                    other => return other,
                }
            }
        })?;
        match next {
            None => Ok(None),
            Some(Ok(chunk)) => convert::table(py, self.kind, &[chunk]).map(Some),
            Some(Err(e)) => Err(error::convert(e)),
        }
    }
}

impl MarketEnv {
    fn env(&self) -> PyResult<core::MarketEnv> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .clone()
            .ok_or_else(|| PyRuntimeError::new_err("this MarketEnv is closed"))
    }

    fn collect(&self, py: Python<'_>, request: Request) -> PyResult<PyObject> {
        let (env, kind) = (self.env()?, request.kind);
        let chunks = runtime::wait(
            py,
            async move { stream(&env, request).try_collect::<Vec<_>>().await },
        )?;
        convert::table(py, kind, &chunks.map_err(error::convert)?)
    }

    fn iterate(&self, request: Request, watch: bool) -> PyResult<Tables> {
        let env = self.env()?;
        let kind = request.kind;
        let _context = runtime::runtime()?.enter();
        let chunks = if watch {
            env.watch(request)
        } else {
            stream(&env, request)
        };
        Ok(Tables {
            kind,
            stream: Arc::new(tokio::sync::Mutex::new(chunks)),
        })
    }
}

fn stream(env: &core::MarketEnv, request: Request) -> core::ChunkStream {
    match request.kind {
        DataKind::Trades => {
            let query = TradeQuery::new(request.instrument, request.range);
            env.trades(query.provider(request.provider).cache(request.cache))
        }
        DataKind::Bars(resolution) => {
            let query = BarQuery::new(request.instrument, resolution, request.range);
            env.bars(query.provider(request.provider).cache(request.cache))
        }
        _ => futures::stream::empty().boxed(),
    }
}

/// A bar request when a resolution is given, otherwise a trade request.
fn request(
    instrument: &str,
    start: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
    resolution: Option<&str>,
    provider: Option<&Bound<'_, PyAny>>,
    cache: &str,
) -> PyResult<Request> {
    let instrument = convert::instrument(instrument)?;
    let range = convert::range(start, end)?;
    let (choice, policy) = (convert::providers(provider)?, convert::cache(cache)?);
    Ok(match resolution {
        Some(text) => BarQuery::new(instrument, convert::resolution(text)?, range)
            .provider(choice)
            .cache(policy)
            .request(),
        None => TradeQuery::new(instrument, range)
            .provider(choice)
            .cache(policy)
            .request(),
    })
}

fn channel(name: &str) -> PyResult<Channel> {
    match name {
        "trades" => Ok(Channel::Trades),
        "quotes" => Ok(Channel::Quotes),
        "book" => Ok(Channel::Book),
        _ => Err(PyValueError::new_err(
            "channels are \"trades\", \"quotes\" and \"book\"",
        )),
    }
}

#[pymethods]
impl MarketEnv {
    /// `providers` sets which load, in fallback order. `tokens` maps a
    /// provider to its API token, for `nobitex`, `wallex` and `abantether`.
    #[new]
    #[pyo3(signature = (cache_dir = "data", providers = None, *, tokens = None))]
    fn new(
        cache_dir: &str,
        providers: Option<Vec<String>>,
        tokens: Option<std::collections::HashMap<String, String>>,
    ) -> PyResult<Self> {
        let store = ParquetStore::open(cache_dir).map_err(error::convert)?;
        let names = providers.unwrap_or_else(|| {
            [
                "coinbase",
                "nobitex",
                "wallex",
                "bitpin",
                "ramzinex",
                "abantether",
            ]
            .map(String::from)
            .to_vec()
        });
        let mut builder = core::MarketEnv::builder(store);
        let mut tokens = tokens.unwrap_or_default();
        for name in names {
            let token = tokens.remove(&name);
            // A token passed in wins over the environment.
            macro_rules! adapter {
                ($kind:ident) => {
                    match &token {
                        Some(t) => $kind::new().and_then(|a| a.with_token(t)),
                        None => $kind::from_env(),
                    }
                    .map_err(error::convert)?
                };
            }
            // These log in with a key and a secret, read from the environment.
            macro_rules! login {
                ($kind:ident) => {
                    match &token {
                        Some(_) => {
                            return Err(PyValueError::new_err(format!(
                                "{name} uses a key and secret from environment variables"
                            )))
                        }
                        None => $kind::from_env().map_err(error::convert)?,
                    }
                };
            }
            builder = match name.as_str() {
                "coinbase" | "fake" if token.is_some() => {
                    return Err(PyValueError::new_err(format!("{name} takes no token")));
                }
                "coinbase" => builder.adapter(Coinbase::new().map_err(error::convert)?),
                "nobitex" => builder.adapter(adapter!(Nobitex)),
                "wallex" => builder.adapter(adapter!(Wallex)),
                "bitpin" => builder.adapter(login!(Bitpin)),
                "ramzinex" => builder.adapter(login!(Ramzinex)),
                "abantether" => builder.adapter(adapter!(AbanTether)),
                "fake" => builder.adapter(FakeAdapter::default()),
                other => return Err(PyValueError::new_err(format!("unknown provider {other:?}"))),
            };
        }
        if let Some(name) = tokens.keys().next() {
            return Err(PyValueError::new_err(format!(
                "token for a provider that is not loaded: {name}"
            )));
        }
        let env = builder.build().map_err(error::convert)?;
        Ok(Self {
            inner: Mutex::new(Some(env)),
        })
    }

    /// Releases the cache directory once open iterators are gone too.
    fn close(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    #[pyo3(signature = (*_args))]
    fn __exit__(&self, _args: &Bound<'_, pyo3::types::PyTuple>) {
        self.close();
    }

    #[pyo3(signature = (instrument, start, end, resolution = "1m", *, provider = None, cache = "default"))]
    fn bars(
        &self,
        py: Python<'_>,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        resolution: &str,
        provider: Option<&Bound<'_, PyAny>>,
        cache: &str,
    ) -> PyResult<PyObject> {
        self.collect(
            py,
            request(instrument, start, end, Some(resolution), provider, cache)?,
        )
    }

    #[pyo3(signature = (instrument, start, end, resolution = "1m", *, provider = None, cache = "default"))]
    fn iter_bars(
        &self,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        resolution: &str,
        provider: Option<&Bound<'_, PyAny>>,
        cache: &str,
    ) -> PyResult<Tables> {
        self.iterate(
            request(instrument, start, end, Some(resolution), provider, cache)?,
            false,
        )
    }

    #[pyo3(signature = (instrument, start, end, *, provider = None, cache = "default"))]
    fn trades(
        &self,
        py: Python<'_>,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        provider: Option<&Bound<'_, PyAny>>,
        cache: &str,
    ) -> PyResult<PyObject> {
        self.collect(py, request(instrument, start, end, None, provider, cache)?)
    }

    #[pyo3(signature = (instrument, start, end, *, provider = None, cache = "default"))]
    fn iter_trades(
        &self,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        provider: Option<&Bound<'_, PyAny>>,
        cache: &str,
    ) -> PyResult<Tables> {
        self.iterate(request(instrument, start, end, None, provider, cache)?, false)
    }

    #[pyo3(signature = (instrument, since, resolution = "1m", *, provider = None))]
    fn watch_bars(
        &self,
        instrument: &str,
        since: &Bound<'_, PyAny>,
        resolution: &str,
        provider: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Tables> {
        self.iterate(
            request(instrument, since, since, Some(resolution), provider, "default")?,
            true,
        )
    }

    #[pyo3(signature = (instrument, since, *, provider = None))]
    fn watch_trades(
        &self,
        instrument: &str,
        since: &Bound<'_, PyAny>,
        provider: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Tables> {
        self.iterate(
            request(instrument, since, since, None, provider, "default")?,
            true,
        )
    }

    /// Downloads into the cache. Without a resolution, trades.
    #[pyo3(signature = (instrument, start, end, resolution = None, *, provider = None))]
    fn prefetch(
        &self,
        py: Python<'_>,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        resolution: Option<&str>,
        provider: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let env = self.env()?;
        let request = request(instrument, start, end, resolution, provider, "default")?;
        runtime::wait(py, async move { env.prefetch(request).await })?.map_err(error::convert)
    }

    #[pyo3(signature = (instrument, start, end, resolution = None, *, provider = None))]
    fn coverage(
        &self,
        py: Python<'_>,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        resolution: Option<&str>,
        provider: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Vec<PyObject>> {
        let env = self.env()?;
        let request = request(instrument, start, end, resolution, provider, "default")?;
        let found = runtime::wait(py, async move { env.coverage(request).await })?.map_err(error::convert)?;
        let ranges = |list: &[core::TimeRange]| -> PyResult<Vec<(PyObject, PyObject)>> {
            list.iter()
                .map(|r| Ok((convert::datetime(py, r.start)?, convert::datetime(py, r.end)?)))
                .collect()
        };
        found
            .iter()
            .map(|c| {
                let out = PyDict::new(py);
                out.set_item("provider", &c.provider.0)?;
                out.set_item("covered", ranges(&c.covered)?)?;
                out.set_item("missing", ranges(&c.missing)?)?;
                Ok(out.into_any().unbind())
            })
            .collect()
    }

    #[pyo3(signature = (instrument, start, end, resolution = None, *, provider = None))]
    fn invalidate(
        &self,
        py: Python<'_>,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
        resolution: Option<&str>,
        provider: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let env = self.env()?;
        let request = request(instrument, start, end, resolution, provider, "default")?;
        runtime::wait(py, async move { env.invalidate(request).await })?.map_err(error::convert)
    }

    fn providers(&self, py: Python<'_>) -> PyResult<Vec<PyObject>> {
        self.env()?
            .providers()
            .into_iter()
            .map(|(id, caps)| {
                let out = PyDict::new(py);
                out.set_item("id", id.0)?;
                out.set_item(
                    "resolutions",
                    caps.bars.iter().map(|r| r.secs()).collect::<Vec<_>>(),
                )?;
                out.set_item("trades", caps.trades)?;
                let channels: Vec<String> = caps
                    .channels
                    .iter()
                    .map(|c| format!("{c:?}").to_lowercase())
                    .collect();
                out.set_item("channels", channels)?;
                Ok(out.into_any().unbind())
            })
            .collect()
    }

    fn instruments(&self, py: Python<'_>, provider: &str) -> PyResult<Vec<String>> {
        let (env, id) = (self.env()?, ProviderId::new(provider));
        let found = runtime::wait(py, async move { env.instruments(&id).await })?.map_err(error::convert)?;
        Ok(found.into_iter().map(String::from).collect())
    }

    fn instrument_info(&self, py: Python<'_>, provider: &str, instrument: &str) -> PyResult<PyObject> {
        let (env, id) = (self.env()?, ProviderId::new(provider));
        let instrument = convert::instrument(instrument)?;
        let info = runtime::wait(py, async move { env.instrument(&id, &instrument).await })?
            .map_err(error::convert)?;
        let optional = |value: Option<String>| value.map(|v| convert::decimal(py, v)).transpose();
        let out = PyDict::new(py);
        out.set_item("instrument", info.instrument.as_str())?;
        out.set_item("price_step", convert::decimal(py, info.price_step)?)?;
        out.set_item("quantity_step", convert::decimal(py, info.quantity_step)?)?;
        out.set_item(
            "min_quantity",
            optional(info.min_quantity.map(|v| v.to_string()))?,
        )?;
        out.set_item(
            "min_notional",
            optional(info.min_notional.map(|v| v.to_string()))?,
        )?;
        out.set_item("trading", info.trading)?;
        Ok(out.into_any().unbind())
    }

    #[pyo3(signature = (provider, instrument, depth = 10))]
    fn order_book(
        &self,
        py: Python<'_>,
        provider: &str,
        instrument: &str,
        depth: usize,
    ) -> PyResult<PyObject> {
        let (env, id) = (self.env()?, ProviderId::new(provider));
        let instrument = convert::instrument(instrument)?;
        let book = runtime::wait(py, async move { env.order_book(&id, &instrument, depth).await })?
            .map_err(error::convert)?;
        convert::order_book(py, &book)
    }

    /// `instruments` and `channels` are lists. `record` is how many seconds to keep events.
    #[pyo3(signature = (provider, instruments, channels = None, *, buffer = 10_000, record = None))]
    fn subscribe(
        &self,
        py: Python<'_>,
        provider: &str,
        instruments: Vec<String>,
        channels: Option<Vec<String>>,
        buffer: usize,
        record: Option<f64>,
    ) -> PyResult<live::Subscription> {
        let (env, id) = (self.env()?, ProviderId::new(provider));
        let instruments = instruments
            .iter()
            .map(|i| convert::instrument(i))
            .collect::<PyResult<Vec<_>>>()?;
        let channels = channels
            .unwrap_or_else(|| vec!["trades".into()])
            .iter()
            .map(|c| channel(c))
            .collect::<PyResult<Vec<_>>>()?;
        let record = record.map(convert::seconds).transpose()?;
        let options = core::SubscribeOptions { buffer, record };
        let events = runtime::wait(py, async move {
            env.subscribe_with(&id, instruments, channels, options).await
        })?
        .map_err(error::convert)?;
        Ok(live::Subscription::new(events))
    }

    #[pyo3(signature = (provider, instrument, depth = 10))]
    fn live_book(
        &self,
        py: Python<'_>,
        provider: &str,
        instrument: &str,
        depth: usize,
    ) -> PyResult<live::LiveBook> {
        let (env, id) = (self.env()?, ProviderId::new(provider));
        let instrument = convert::instrument(instrument)?;
        let book = runtime::wait(py, async move { env.live_book(&id, &instrument, depth).await })?
            .map_err(error::convert)?;
        Ok(live::LiveBook::new(book))
    }

    fn health(&self, py: Python<'_>, provider: &str) -> PyResult<PyObject> {
        let health = self
            .env()?
            .health(&ProviderId::new(provider))
            .map_err(error::convert)?;
        let out = PyDict::new(py);
        out.set_item("connected", health.connected)?;
        out.set_item("events", health.events)?;
        out.set_item("gaps", health.gaps)?;
        out.set_item("dropped", health.dropped)?;
        out.set_item(
            "last_event",
            health.last_event.map(|t| convert::datetime(py, t)).transpose()?,
        )?;
        out.set_item("lag_seconds", health.lag.map(|d| d.as_secs_f64()))?;
        out.set_item("last_error", health.last_error)?;
        Ok(out.into_any().unbind())
    }

    /// Recorded events in pages (lists of dicts).
    fn recorded(
        &self,
        provider: &str,
        instrument: &str,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
    ) -> PyResult<live::Recorded> {
        let query = core::RecordedQuery::new(
            ProviderId::new(provider),
            convert::instrument(instrument)?,
            convert::range(start, end)?,
        );
        Ok(live::Recorded::new(self.env()?.recorded(query)))
    }
}
