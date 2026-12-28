//! Typed store and secret-store errors.
//!
//! Errors carry only stable operation, field, and rule tokens. Raw SQLite,
//! filesystem, or keychain error text is never stored in an error, so database
//! rows, file paths, and secret material cannot leak through logging or IPC.

use std::fmt;

/// Category of a database-layer failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DatabaseErrorKind {
    /// SQLite reported a malformed database image.
    Corrupt,
    /// The file is not a SQLite database.
    NotADatabase,
    /// A constraint was violated (unique, check, or foreign key).
    Constraint,
    /// The database is busy or locked by another connection.
    Busy,
    /// The database is read-only.
    ReadOnly,
    /// Any other SQLite failure.
    Other,
}

impl DatabaseErrorKind {
    /// Returns the stable `snake_case` token for this category.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Corrupt => "corrupt",
            Self::NotADatabase => "not_a_database",
            Self::Constraint => "constraint",
            Self::Busy => "busy",
            Self::ReadOnly => "read_only",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for DatabaseErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Maps a rusqlite error to a stable category without retaining its message.
pub(crate) fn classify_database_error(error: &rusqlite::Error) -> DatabaseErrorKind {
    match error {
        rusqlite::Error::SqliteFailure(inner, _) => match inner.code {
            rusqlite::ffi::ErrorCode::DatabaseCorrupt => DatabaseErrorKind::Corrupt,
            rusqlite::ffi::ErrorCode::NotADatabase => DatabaseErrorKind::NotADatabase,
            rusqlite::ffi::ErrorCode::ConstraintViolation => DatabaseErrorKind::Constraint,
            rusqlite::ffi::ErrorCode::DatabaseBusy | rusqlite::ffi::ErrorCode::DatabaseLocked => {
                DatabaseErrorKind::Busy
            }
            rusqlite::ffi::ErrorCode::ReadOnly => DatabaseErrorKind::ReadOnly,
            _ => DatabaseErrorKind::Other,
        },
        _ => DatabaseErrorKind::Other,
    }
}

/// Typed failure returned by every [`crate::Store`] operation.
///
/// No variant stores raw SQLite or operating-system error text, SQL
/// parameters, file paths, or user-entered values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// A caller-supplied value failed validation.
    #[error("invalid {field} ({rule})")]
    InvalidInput {
        /// Input field name.
        field: &'static str,
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A record that must be unique already exists.
    #[error("{entity} already exists")]
    AlreadyExists {
        /// Entity name.
        entity: &'static str,
    },
    /// A referenced record does not exist.
    #[error("{entity} not found")]
    NotFound {
        /// Entity name.
        entity: &'static str,
    },
    /// SQLite reported a failure during an operation.
    #[error("database operation failed: {operation} ({kind})")]
    Database {
        /// Stable operation token.
        operation: &'static str,
        /// Error category.
        kind: DatabaseErrorKind,
    },
    /// The database schema is newer than this build supports.
    ///
    /// The database is left untouched so a newer build can still open it.
    #[error("database schema version {found} is newer than supported version {supported}")]
    SchemaTooNew {
        /// Schema version found in the database.
        found: u32,
        /// Highest schema version supported by this build.
        supported: u32,
    },
    /// A schema migration failed; its transaction was rolled back.
    #[error("database migration failed at version {version}")]
    Migration {
        /// Migration version that failed.
        version: u32,
    },
    /// A corrupt database could not be moved aside for recovery.
    #[error("corrupt database recovery failed during {operation}")]
    Recovery {
        /// Recovery step that failed.
        operation: &'static str,
    },
    /// A filesystem operation failed.
    #[error("storage I/O failed during {operation}")]
    Io {
        /// Stable operation token.
        operation: &'static str,
    },
    /// The internal connection lock was poisoned by an earlier panic.
    #[error("store is unavailable during {operation}")]
    Unavailable {
        /// Stable operation token.
        operation: &'static str,
    },
    /// A blocking database task failed or was cancelled.
    #[error("background store task failed during {operation}")]
    Task {
        /// Stable operation token.
        operation: &'static str,
    },
}

/// Error returned when constructing a [`crate::SecretKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SecretKeyError {
    /// The key was empty.
    #[error("secret key is empty")]
    Empty,
    /// The key exceeded the maximum length.
    #[error("secret key exceeds {max} characters")]
    TooLong {
        /// Inclusive maximum length in characters.
        max: usize,
    },
    /// The key contained a character outside lowercase ASCII letters, digits,
    /// `.`, `_`, and `-`.
    #[error("secret key contains an invalid character")]
    InvalidCharacter,
    /// The key did not start and end with a lowercase ASCII letter or digit.
    #[error("secret key must start and end with a lowercase ASCII letter or digit")]
    InvalidEdges,
}

/// Typed failure returned by every [`crate::SecretStore`] operation.
///
/// Variants carry only a stable operation token and never the secret value or
/// the underlying keychain error text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SecretError {
    /// A secret value failed validation.
    #[error("invalid secret value ({rule})")]
    InvalidValue {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// The OS keychain is unavailable (missing service, locked session, or
    /// platform error).
    #[error("secret store unavailable during {operation}")]
    Unavailable {
        /// Stable operation token.
        operation: &'static str,
    },
    /// The OS keychain denied access to the entry.
    #[error("secret store access denied during {operation}")]
    AccessDenied {
        /// Stable operation token.
        operation: &'static str,
    },
    /// The stored entry could not be decoded or was malformed.
    #[error("secret store returned unreadable data during {operation}")]
    CorruptEntry {
        /// Stable operation token.
        operation: &'static str,
    },
    /// More than one keychain entry matched the requested key.
    #[error("secret entry is ambiguous during {operation}")]
    Ambiguous {
        /// Stable operation token.
        operation: &'static str,
    },
    /// The backend does not support the requested operation.
    #[error("secret store does not support {operation}")]
    Unsupported {
        /// Stable operation token.
        operation: &'static str,
    },
    /// A blocking keychain task failed or was cancelled.
    #[error("background secret task failed during {operation}")]
    Task {
        /// Stable operation token.
        operation: &'static str,
    },
}
