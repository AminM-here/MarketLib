pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Worth retrying: timeouts, rate limits, server errors.
    #[error("temporary failure: {0}")]
    Transient(String),
    #[error("provider failure: {0}")]
    Provider(String),
    #[error("storage failure: {0}")]
    Storage(String),
    #[error("unknown instrument: {0}")]
    UnknownInstrument(String),
    #[error("no registered provider can serve this request")]
    NoProvider,
    /// The provider does not offer this data, such as history that is too old.
    #[error("not available from the provider: {0}")]
    Unavailable(String),
    #[error("data is not in the cache (offline query)")]
    NotCached,
    #[error("invalid input: {0}")]
    Invalid(String),
}
