//! One Python exception per kind of MarketLib error.

use marketlib_core::Error;
use pyo3::{create_exception, exceptions::PyException, prelude::*};

create_exception!(marketlib, MarketLibError, PyException);
create_exception!(marketlib, TransientError, MarketLibError);
create_exception!(marketlib, ProviderError, MarketLibError);
create_exception!(marketlib, StorageError, MarketLibError);
create_exception!(marketlib, UnknownInstrumentError, MarketLibError);
create_exception!(marketlib, NoProviderError, MarketLibError);
create_exception!(marketlib, UnavailableError, MarketLibError);
create_exception!(marketlib, NotCachedError, MarketLibError);

pub fn convert(e: Error) -> PyErr {
    let message = e.to_string();
    match e {
        Error::Transient(_) => TransientError::new_err(message),
        Error::Provider(_) => ProviderError::new_err(message),
        Error::Storage(_) => StorageError::new_err(message),
        Error::UnknownInstrument(_) => UnknownInstrumentError::new_err(message),
        Error::NoProvider => NoProviderError::new_err(message),
        Error::Unavailable(_) => UnavailableError::new_err(message),
        Error::NotCached => NotCachedError::new_err(message),
        Error::Invalid(_) => pyo3::exceptions::PyValueError::new_err(message),
        _ => MarketLibError::new_err(message),
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("MarketLibError", py.get_type::<MarketLibError>())?;
    m.add("TransientError", py.get_type::<TransientError>())?;
    m.add("ProviderError", py.get_type::<ProviderError>())?;
    m.add("StorageError", py.get_type::<StorageError>())?;
    m.add("UnknownInstrumentError", py.get_type::<UnknownInstrumentError>())?;
    m.add("NoProviderError", py.get_type::<NoProviderError>())?;
    m.add("UnavailableError", py.get_type::<UnavailableError>())?;
    m.add("NotCachedError", py.get_type::<NotCachedError>())
}
