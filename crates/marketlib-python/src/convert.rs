//! Between Python values and MarketLib types.

use std::{sync::Arc, time::Duration};

use arrow_array::{ArrayRef, Decimal128Array, RecordBatch, TimestampNanosecondArray, UInt64Array};
use arrow_pyarrow::ToPyArrow;
use arrow_schema::{DataType, Field, Schema, TimeUnit};
use marketlib_core::{
    CachePolicy, Chunk, DataKind, Event, EventData, Gap, Instrument, Level, OrderBook, ProviderChoice,
    ProviderId, Records, Resolution, Source, TimeRange, Timestamp, SCALE,
};
use pyo3::{
    exceptions::{PyRuntimeError, PyValueError},
    prelude::*,
    types::{PyDict, PyList, PyString},
};

use crate::error;

pub fn instrument(text: &str) -> PyResult<Instrument> {
    Instrument::new(text).map_err(error::convert)
}

/// Unix seconds, a `datetime`, or ISO 8601 text. Without a zone it is UTC.
pub fn timestamp(value: &Bound<'_, PyAny>) -> PyResult<Timestamp> {
    let py = value.py();
    if let Ok(seconds) = value.extract::<i64>() {
        return Ok(Timestamp::from_secs(seconds));
    }
    if let Ok(seconds) = value.extract::<f64>() {
        if !seconds.is_finite() {
            return Err(PyValueError::new_err("time must be finite"));
        }
        return Ok(Timestamp((seconds * 1e9) as i64));
    }
    let datetime = py.import("datetime")?;
    let class = datetime.getattr("datetime")?;
    let mut moment = if value.is_instance_of::<PyString>() {
        let text: String = value.extract()?;
        class.call_method1("fromisoformat", (text.replace('Z', "+00:00"),))?
    } else if value.is_instance(&class)? {
        value.clone()
    } else {
        return Err(PyValueError::new_err(
            "time must be seconds, a datetime or ISO 8601 text",
        ));
    };
    let utc = datetime.getattr("timezone")?.getattr("utc")?;
    if moment.getattr("tzinfo")?.is_none() {
        let zone = PyDict::new(py);
        zone.set_item("tzinfo", &utc)?;
        moment = moment.call_method("replace", (), Some(&zone))?;
    }
    let epoch = class.call1((1970, 1, 1, 0, 0, 0, 0, &utc))?;
    let delta = moment.call_method1("__sub__", (epoch,))?;
    let part = |name: &str| -> PyResult<i64> { delta.getattr(name)?.extract() };
    let micros = (part("days")? * 86_400 + part("seconds")?) * 1_000_000 + part("microseconds")?;
    Ok(Timestamp(micros.saturating_mul(1_000)))
}

pub fn range(start: &Bound<'_, PyAny>, end: &Bound<'_, PyAny>) -> PyResult<TimeRange> {
    TimeRange::new(timestamp(start)?, timestamp(end)?).map_err(error::convert)
}

/// Seconds, or a number followed by `s`, `m`, `h` or `d`.
pub fn resolution(text: &str) -> PyResult<Resolution> {
    let (number, unit) = match text.char_indices().last() {
        Some((i, 's')) => (&text[..i], 1),
        Some((i, 'm')) => (&text[..i], 60),
        Some((i, 'h')) => (&text[..i], 3_600),
        Some((i, 'd')) => (&text[..i], 86_400),
        _ => (text, 1),
    };
    let seconds = number.parse::<u32>().ok().and_then(|n| n.checked_mul(unit));
    let seconds = seconds.ok_or_else(|| PyValueError::new_err(format!("bad resolution {text:?}")))?;
    Resolution::from_secs(seconds).map_err(error::convert)
}

/// A provider name, a list of them in fallback order, or `None` for any.
pub fn providers(value: Option<&Bound<'_, PyAny>>) -> PyResult<ProviderChoice> {
    let Some(value) = value else {
        return Ok(ProviderChoice::Any);
    };
    let names: Vec<String> = match value.extract::<String>() {
        Ok(name) => vec![name],
        Err(_) => value.extract()?,
    };
    Ok(ProviderChoice::Prefer(
        names.into_iter().map(ProviderId::new).collect(),
    ))
}

pub fn cache(policy: &str) -> PyResult<CachePolicy> {
    match policy {
        "default" => Ok(CachePolicy::Default),
        "offline" => Ok(CachePolicy::Offline),
        "refresh" => Ok(CachePolicy::Refresh),
        _ => Err(PyValueError::new_err(
            "cache must be \"default\", \"offline\" or \"refresh\"",
        )),
    }
}

fn arrow(e: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

fn times(values: impl Iterator<Item = Timestamp>) -> ArrayRef {
    let array: TimestampNanosecondArray = values.map(|t| t.0).collect::<Vec<_>>().into();
    Arc::new(array.with_timezone("UTC"))
}

fn decimals(values: impl Iterator<Item = i128>) -> PyResult<ArrayRef> {
    let array = Decimal128Array::from(values.collect::<Vec<_>>());
    Ok(Arc::new(
        array.with_precision_and_scale(38, SCALE as i8).map_err(arrow)?,
    ))
}

fn schema(kind: DataKind) -> Schema {
    let time = Field::new(
        "time",
        DataType::Timestamp(TimeUnit::Nanosecond, Some("UTC".into())),
        false,
    );
    let decimal = |name: &str| Field::new(name, DataType::Decimal128(38, SCALE as i8), false);
    let mut fields = vec![time];
    match kind {
        DataKind::Trades => {
            fields.extend([decimal("price"), decimal("quantity")]);
            fields.push(Field::new("id", DataType::UInt64, false));
        }
        _ => fields.extend(["open", "high", "low", "close", "volume"].map(decimal)),
    }
    Schema::new(fields)
}

fn batch(records: &Records, schema: Arc<Schema>) -> PyResult<RecordBatch> {
    let columns: Vec<ArrayRef> = match records {
        Records::Bars(v) => vec![
            times(v.iter().map(|b| b.time)),
            decimals(v.iter().map(|b| b.open.0))?,
            decimals(v.iter().map(|b| b.high.0))?,
            decimals(v.iter().map(|b| b.low.0))?,
            decimals(v.iter().map(|b| b.close.0))?,
            decimals(v.iter().map(|b| b.volume.0))?,
        ],
        Records::Trades(v) => vec![
            times(v.iter().map(|t| t.time)),
            decimals(v.iter().map(|t| t.price.0))?,
            decimals(v.iter().map(|t| t.quantity.0))?,
            Arc::new(
                v.iter()
                    .map(|t| t.id)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .collect::<UInt64Array>(),
            ),
        ],
        _ => return Err(PyRuntimeError::new_err("unsupported record type")),
    };
    RecordBatch::try_new(schema, columns).map_err(arrow)
}

/// A `pyarrow.Table`. Its schema metadata names the provider and the source.
pub fn table(py: Python<'_>, kind: DataKind, chunks: &[Chunk]) -> PyResult<PyObject> {
    let mut metadata = std::collections::HashMap::new();
    if let Some(first) = chunks.first() {
        metadata.insert("provider".to_string(), first.provider.0.clone());
        let source = if first.source == Source::Native {
            "native"
        } else {
            "built"
        };
        metadata.insert("source".to_string(), source.to_string());
    }
    let schema = Arc::new(schema(kind).with_metadata(metadata));
    let batches = PyList::empty(py);
    for chunk in chunks {
        batches.append(batch(&chunk.records, schema.clone())?.to_pyarrow(py)?)?;
    }
    let arguments = (batches, schema.as_ref().to_pyarrow(py)?);
    Ok(py
        .import("pyarrow")?
        .getattr("Table")?
        .call_method1("from_batches", arguments)?
        .unbind())
}

pub fn decimal(py: Python<'_>, value: impl std::fmt::Display) -> PyResult<PyObject> {
    Ok(py
        .import("decimal")?
        .getattr("Decimal")?
        .call1((value.to_string(),))?
        .unbind())
}

/// An aware `datetime`, to the microsecond.
pub fn datetime(py: Python<'_>, time: Timestamp) -> PyResult<PyObject> {
    let module = py.import("datetime")?;
    let utc = module.getattr("timezone")?.getattr("utc")?;
    let epoch = module.getattr("datetime")?.call1((1970, 1, 1, 0, 0, 0, 0, utc))?;
    let delta = module
        .getattr("timedelta")?
        .call1((0, 0, time.0.div_euclid(1_000)))?;
    Ok(epoch.call_method1("__add__", (delta,))?.unbind())
}

fn level(py: Python<'_>, level: &Level) -> PyResult<(PyObject, PyObject)> {
    Ok((decimal(py, level.price)?, decimal(py, level.quantity)?))
}

fn levels(py: Python<'_>, side: &[Level]) -> PyResult<Vec<(PyObject, PyObject)>> {
    side.iter().map(|l| level(py, l)).collect()
}

pub fn order_book(py: Python<'_>, book: &OrderBook) -> PyResult<PyObject> {
    let out = PyDict::new(py);
    out.set_item("time", datetime(py, book.time)?)?;
    out.set_item("bids", levels(py, &book.bids)?)?;
    out.set_item("asks", levels(py, &book.asks)?)?;
    out.set_item("sequence", book.sequence)?;
    Ok(out.into_any().unbind())
}

/// A dict with a `type` key, plus the fields of that type.
pub fn event(py: Python<'_>, event: &Event) -> PyResult<PyObject> {
    let out = PyDict::new(py);
    out.set_item("provider", &event.provider.0)?;
    out.set_item("instrument", event.instrument.as_str())?;
    out.set_item("exchange_time", datetime(py, event.exchange_time)?)?;
    out.set_item("received", datetime(py, event.received)?)?;
    out.set_item("sequence", event.sequence)?;
    let kind = match &event.data {
        EventData::Trade(t) => {
            out.set_item("price", decimal(py, t.price)?)?;
            out.set_item("quantity", decimal(py, t.quantity)?)?;
            out.set_item("id", t.id)?;
            "trade"
        }
        EventData::Quote { bid, ask } => {
            out.set_item("bid", level(py, bid)?)?;
            out.set_item("ask", level(py, ask)?)?;
            "quote"
        }
        EventData::BookSnapshot(book) => {
            out.set_item("bids", levels(py, &book.bids)?)?;
            out.set_item("asks", levels(py, &book.asks)?)?;
            "book_snapshot"
        }
        EventData::BookUpdate { bids, asks } => {
            out.set_item("bids", levels(py, bids)?)?;
            out.set_item("asks", levels(py, asks)?)?;
            "book_update"
        }
        EventData::Gap(gap) => {
            let (reason, count) = match gap {
                Gap::Missed(n) => ("missed", Some(*n)),
                Gap::Dropped(n) => ("dropped", Some(*n)),
                _ => ("disconnected", None),
            };
            out.set_item("reason", reason)?;
            out.set_item("count", count)?;
            "gap"
        }
        _ => "unknown",
    };
    out.set_item("type", kind)?;
    Ok(out.into_any().unbind())
}

pub fn seconds(value: f64) -> PyResult<Duration> {
    Duration::try_from_secs_f64(value).map_err(|_| PyValueError::new_err("duration must be zero or more"))
}
