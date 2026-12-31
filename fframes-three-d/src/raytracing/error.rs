use std::{error::Error, fmt};

/// Failure of an explicitly requested ray-tracing device or render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceError {
    /// The requested API is missing, disabled or could not create a device.
    Unavailable(String),
    /// A scene exceeds a buffer or dispatch limit.
    Limit(String),
    /// A shader or its bindings did not pass GPU validation.
    Validation(String),
    /// A completed tile could not be read back.
    Readback,
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(reason) => write!(f, "ray-tracing device unavailable: {reason}"),
            Self::Limit(reason) => write!(f, "ray-tracing limit: {reason}"),
            Self::Validation(reason) => write!(f, "invalid ray-tracing pipeline: {reason}"),
            Self::Readback => f.write_str("failed to read the ray-tracing tile"),
        }
    }
}

impl Error for TraceError {}
