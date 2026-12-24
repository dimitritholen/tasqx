//! Why a setup was refused, for a program to act on: `reason` in the `data` of
//! the error, beside the sentence for a person (D381).

use serde_json::{json, Value};
use tasqx_core::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    /// The passphrase does not open the copy that is there.
    WrongPassphrase,
    /// There was no copy, and now there is.
    CopyArrived,
    /// There was a copy, and now there is none.
    CopyGone,
    /// The store syncs elsewhere now than the person was shown.
    ConnectionChanged,
    /// A join code leads to a bucket without a copy.
    NoCopy,
    /// It is not a join code, or has a typing mistake.
    BadCode,
}

impl Reason {
    pub(super) fn name(self) -> &'static str {
        match self {
            Reason::WrongPassphrase => "wrong_passphrase",
            Reason::CopyArrived => "copy_arrived",
            Reason::CopyGone => "copy_gone",
            Reason::ConnectionChanged => "connection_changed",
            Reason::NoCopy => "no_copy",
            Reason::BadCode => "bad_code",
        }
    }

    /// `error`, with this as its reason.
    pub(super) fn of(self, error: ApiError) -> ApiError {
        let data = error.data.filter(Value::is_object);
        let mut data = data.unwrap_or_else(|| json!({}));
        data["reason"] = json!(self.name());
        ApiError {
            data: Some(data),
            ..error
        }
    }

    pub(super) fn is_of(self, error: &ApiError) -> bool {
        let data = error.data.as_ref();
        data.is_some_and(|data| data["reason"] == self.name())
    }
}
