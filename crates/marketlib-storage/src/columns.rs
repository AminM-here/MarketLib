//! Records to and from Parquet files.

use std::{fs::File, path::Path, sync::Arc};

use arrow_array::{
    types::{Decimal128Type, TimestampNanosecondType, UInt64Type},
    Array, ArrayRef, ArrowPrimitiveType, Decimal128Array, PrimitiveArray, RecordBatch,
    TimestampNanosecondArray, UInt64Array,
};
use marketlib_core::{Bar, DataKind, Error, Price, Quantity, Records, Result, Timestamp, Trade, SCALE};
use parquet::{
    arrow::{arrow_reader::ParquetRecordBatchReaderBuilder, ArrowWriter},
    basic::Compression,
    file::properties::WriterProperties,
};

use crate::memory::empty;

pub fn failed(e: impl std::fmt::Display) -> Error {
    Error::Storage(e.to_string())
}

fn times(values: impl Iterator<Item = Timestamp>) -> ArrayRef {
    let array: TimestampNanosecondArray = values.map(|t| t.0).collect::<Vec<_>>().into();
    Arc::new(array.with_timezone("UTC"))
}

fn decimals(values: impl Iterator<Item = i128>) -> Result<ArrayRef> {
    let array = Decimal128Array::from(values.collect::<Vec<_>>());
    Ok(Arc::new(
        array.with_precision_and_scale(38, SCALE as i8).map_err(failed)?,
    ))
}

fn batch(records: &Records) -> Result<RecordBatch> {
    let columns = match records {
        Records::Bars(v) => vec![
            ("time", times(v.iter().map(|b| b.time))),
            ("open", decimals(v.iter().map(|b| b.open.0))?),
            ("high", decimals(v.iter().map(|b| b.high.0))?),
            ("low", decimals(v.iter().map(|b| b.low.0))?),
            ("close", decimals(v.iter().map(|b| b.close.0))?),
            ("volume", decimals(v.iter().map(|b| b.volume.0))?),
        ],
        Records::Trades(v) => vec![
            ("time", times(v.iter().map(|t| t.time))),
            ("price", decimals(v.iter().map(|t| t.price.0))?),
            ("quantity", decimals(v.iter().map(|t| t.quantity.0))?),
            (
                "id",
                Arc::new(
                    v.iter()
                        .map(|t| t.id)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .collect::<UInt64Array>(),
                ) as ArrayRef,
            ),
        ],
        _ => return Err(failed("unsupported record type")),
    };
    RecordBatch::try_from_iter(columns).map_err(failed)
}

/// Writes through a temporary file, so readers never see a partial one.
pub fn save(path: &Path, records: &Records) -> Result<()> {
    let batch = batch(records)?;
    let temporary = path.with_extension("tmp");
    let file = File::create(&temporary).map_err(failed)?;
    let options = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let mut writer = ArrowWriter::try_new(file, batch.schema(), Some(options)).map_err(failed)?;
    writer.write(&batch).map_err(failed)?;
    writer.into_inner().map_err(failed)?.sync_all().map_err(failed)?;
    std::fs::rename(temporary, path).map_err(failed)
}

fn column<T: ArrowPrimitiveType>(batch: &RecordBatch, name: &str) -> Result<PrimitiveArray<T>> {
    let array = batch
        .column_by_name(name)
        .and_then(|c| c.as_any().downcast_ref::<PrimitiveArray<T>>());
    array.cloned().ok_or_else(|| failed(format!("bad column {name}")))
}

pub fn load(path: &Path, kind: DataKind) -> Result<Records> {
    let file = File::open(path).map_err(failed)?;
    let reader = ParquetRecordBatchReaderBuilder::try_new(file)
        .map_err(failed)?
        .build()
        .map_err(failed)?;
    let mut records = empty(kind);
    for batch in reader {
        let batch = batch.map_err(failed)?;
        let time = column::<TimestampNanosecondType>(&batch, "time")?;
        let decimal = |name| column::<Decimal128Type>(&batch, name);
        match &mut records {
            Records::Bars(out) => {
                let (open, high, low) = (decimal("open")?, decimal("high")?, decimal("low")?);
                let (close, volume) = (decimal("close")?, decimal("volume")?);
                out.extend((0..batch.num_rows()).map(|i| Bar {
                    time: Timestamp(time.value(i)),
                    open: Price(open.value(i)),
                    high: Price(high.value(i)),
                    low: Price(low.value(i)),
                    close: Price(close.value(i)),
                    volume: Quantity(volume.value(i)),
                }));
            }
            Records::Trades(out) => {
                let (price, quantity) = (decimal("price")?, decimal("quantity")?);
                let id = column::<UInt64Type>(&batch, "id")?;
                out.extend((0..batch.num_rows()).map(|i| Trade {
                    time: Timestamp(time.value(i)),
                    price: Price(price.value(i)),
                    quantity: Quantity(quantity.value(i)),
                    id: id.value(i),
                }));
            }
            _ => return Err(failed("unsupported record type")),
        }
    }
    Ok(records)
}
