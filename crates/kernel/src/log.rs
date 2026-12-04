//! Typed structured logging contracts with compile-time validated event names.

use crate::names;
use crate::secret::Secret;
use std::time::Duration;

/// Log severity in descending urgency order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Unrecoverable or boundary-crossing error.
    Error,
    /// Unexpected condition the client recovered from.
    Warn,
    /// Significant lifecycle transition.
    Info,
    /// Diagnostic detail.
    Debug,
    /// High-frequency tracing detail.
    Trace,
}

impl Level {
    /// Lowercase wire name for this severity level.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// A named log event shaped `<crate>.<snake_case_name>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LogEvent(&'static str);

impl LogEvent {
    /// Validate an event name, returning `None` when malformed.
    pub const fn try_new(event: &'static str) -> Option<Self> {
        if names::is_valid(event) {
            Some(Self(event))
        } else {
            None
        }
    }

    /// Construct a validated event constant, failing compilation on invalid names.
    ///
    /// # Panics
    /// Panics at compile time inside `const` declarations when `event` is not
    /// shaped `<crate>.<snake_case_name>`.
    #[expect(
        clippy::panic,
        reason = "invalid event constants must fail compilation at the declaration site"
    )]
    pub const fn new(event: &'static str) -> Self {
        match Self::try_new(event) {
            Some(valid) => valid,
            None => panic!("log event must be <crate>.<snake_case_name>"),
        }
    }

    /// Return the static event name.
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    /// Return the `<crate>` prefix of this event.
    pub fn crate_prefix(self) -> &'static str {
        names::prefix_of(self.0)
    }
}

/// Typed field value passed to a [`Logger`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    /// Boolean flag.
    Bool(bool),
    /// Widened integer.
    Int(i128),
    /// Floating-point number.
    Float(f64),
    /// Borrowed string slice.
    Str(&'a str),
    /// Redacted secret placeholder.
    Redacted,
}

/// Conversion into an allocation-free [`Value`].
pub trait LogValue {
    /// Return the loggable representation of this value.
    fn log_value(&self) -> Value<'_>;
}

impl LogValue for bool {
    fn log_value(&self) -> Value<'_> {
        Value::Bool(*self)
    }
}

macro_rules! impl_int_log_value {
    ($($ty:ty),*) => {
        $(
            impl LogValue for $ty {
                fn log_value(&self) -> Value<'_> {
                    Value::Int(i128::from(*self))
                }
            }
        )*
    };
}

impl_int_log_value!(i8, i16, i32, i64, u8, u16, u32, u64);

impl LogValue for usize {
    fn log_value(&self) -> Value<'_> {
        Value::Int(i128::try_from(*self).unwrap_or(i128::MAX))
    }
}

impl LogValue for isize {
    fn log_value(&self) -> Value<'_> {
        Value::Int(i128::try_from(*self).unwrap_or(i128::MAX))
    }
}

impl LogValue for f32 {
    fn log_value(&self) -> Value<'_> {
        Value::Float(f64::from(*self))
    }
}

impl LogValue for f64 {
    fn log_value(&self) -> Value<'_> {
        Value::Float(*self)
    }
}

impl LogValue for str {
    fn log_value(&self) -> Value<'_> {
        Value::Str(self)
    }
}

impl LogValue for String {
    fn log_value(&self) -> Value<'_> {
        Value::Str(self.as_str())
    }
}

impl LogValue for Duration {
    fn log_value(&self) -> Value<'_> {
        Value::Int(i128::try_from(self.as_millis()).unwrap_or(i128::MAX))
    }
}

impl<T> LogValue for Secret<T> {
    fn log_value(&self) -> Value<'_> {
        Value::Redacted
    }
}

impl<T: LogValue + ?Sized> LogValue for &T {
    fn log_value(&self) -> Value<'_> {
        T::log_value(self)
    }
}

/// Sink for structured client telemetry events.
pub trait Logger: Send + Sync {
    /// Returns `true` when an event at `level` should be emitted.
    fn enabled(&self, level: Level, event: LogEvent) -> bool;

    /// Emit one structured event with typed key-value fields.
    fn emit(&self, level: Level, event: LogEvent, fields: &[(&'static str, Value<'_>)]);
}

/// Discards all log events; useful for deterministic unit tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopLogger;

impl Logger for NoopLogger {
    fn enabled(&self, _level: Level, _event: LogEvent) -> bool {
        false
    }

    fn emit(&self, _level: Level, _event: LogEvent, _fields: &[(&'static str, Value<'_>)]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_log_event_names_and_redacts_secret_values() {
        let ok = LogEvent::try_new("kernel.clock_reset").expect("valid event");
        assert_eq!(ok.crate_prefix(), "kernel");

        for bad in [
            "",
            "kernel",
            "Kernel.x",
            "kernel.9x",
            "kernel.a.b",
            "kernel.a-b",
        ] {
            assert!(LogEvent::try_new(bad).is_none(), "must reject {bad:?}");
        }

        let secret = Secret::new("api-token");
        assert_eq!(secret.log_value(), Value::Redacted);
    }
}
