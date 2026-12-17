use crate::Capability;

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("capability `{capability}` is not supported on this platform")]
    Unsupported { capability: Capability },
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl PlatformError {
    #[must_use]
    pub fn is_unsupported(&self) -> bool {
        matches!(self, PlatformError::Unsupported { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_message_names_the_capability() {
        let err = PlatformError::Unsupported {
            capability: Capability::Tray,
        };
        assert_eq!(
            err.to_string(),
            "capability `tray` is not supported on this platform"
        );
        assert!(err.is_unsupported());
    }

    #[test]
    fn io_errors_convert() {
        let err: PlatformError = std::io::Error::other("boom").into();
        assert!(matches!(err, PlatformError::Io(_)));
        assert!(!err.is_unsupported());
    }
}
