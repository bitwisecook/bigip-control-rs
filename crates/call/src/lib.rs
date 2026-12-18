// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The types that every layer shares, below the transports.
//!
//! A [`Call`] goes down through every layer with its deadline and its
//! cancellation. A failure is a [`Problem`] with a stable code, a [`Class`] and
//! the [`Delivery`] that the transport reported. The public [`Error`] is the one
//! taxonomy, and [`Error::retryable`] is the one retry question.

pub mod clock;
pub mod secret;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The budget of one call: a deadline and a cancellation.
#[derive(Clone, Debug, Default)]
pub struct Call {
    deadline: Option<Instant>,
    cancelled: Arc<AtomicBool>,
    forbid_irreversible: bool,
}

impl Call {
    /// A call with no deadline.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A call that ends after the given time.
    #[must_use]
    pub fn within(limit: Duration) -> Self {
        Self {
            deadline: Instant::now().checked_add(limit),
            cancelled: Arc::default(),
            forbid_irreversible: false,
        }
    }

    /// The call, which refuses every step that has no inverse, even one that
    /// a transaction accepted. Its clones refuse them too.
    #[must_use]
    pub fn forbid_irreversible(mut self) -> Self {
        self.forbid_irreversible = true;
        self
    }

    /// True when the call refuses every step that has no inverse.
    #[must_use]
    pub fn forbids_irreversible(&self) -> bool {
        self.forbid_irreversible
    }

    /// The time that is left, if the call has a deadline.
    #[must_use]
    pub fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    /// Stops the call at its next check. Every clone sees it.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Returns a problem if the call was cancelled or its deadline passed.
    ///
    /// # Errors
    /// `cancelled` or `deadline`, with the delivery `not-sent`.
    pub fn check(&self) -> Result<(), Problem> {
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(Problem::new(
                Class::Cancelled,
                "bigip.call.cancelled",
                "the call was cancelled",
            ));
        }
        if self.remaining() == Some(Duration::ZERO) {
            return Err(Problem::new(
                Class::Deadline,
                "bigip.call.deadline",
                "the deadline of the call passed",
            ));
        }
        Ok(())
    }
}

/// What the transport knows about one exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Delivery {
    /// The device did not get the request.
    NotSent,
    /// The device possibly got the request, and no reply came.
    MaybeDelivered,
    /// The device replied.
    Answered,
}

impl Delivery {
    /// The wire spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotSent => "not-sent",
            Self::MaybeDelivered => "maybe-delivered",
            Self::Answered => "answered",
        }
    }
}

/// The class of a problem. A program handles a class, not a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Class {
    /// The request is not correct.
    Invalid,
    /// The build, the driver or the module cannot do this.
    Unsupported,
    /// A secret, a file or a value is not available.
    MissingInput,
    /// The device refused the credentials.
    Unauthenticated,
    /// The role or the partition does not permit it.
    Denied,
    /// The object, the file or the task does not exist.
    NotFound,
    /// The object exists, a lock is held or a fence exists.
    Conflict,
    /// The baseline changed after the plan.
    Stale,
    /// The device examined the change and refused it.
    Refused,
    /// The device or a service did not answer.
    Unavailable,
    /// A limit of the device or of the caller.
    Exhausted,
    /// A phase deadline of a run passed.
    Deadline,
    /// The caller cancelled.
    Cancelled,
    /// A digest, a readback or an invariant does not agree.
    Integrity,
    /// A fault in the library.
    Internal,
    /// A class that this version does not know. It is never retryable.
    Unknown,
}

impl Class {
    /// The wire spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Unsupported => "unsupported",
            Self::MissingInput => "missing-input",
            Self::Unauthenticated => "unauthenticated",
            Self::Denied => "denied",
            Self::NotFound => "not-found",
            Self::Conflict => "conflict",
            Self::Stale => "stale",
            Self::Refused => "refused",
            Self::Unavailable => "unavailable",
            Self::Exhausted => "exhausted",
            Self::Deadline => "deadline",
            Self::Cancelled => "cancelled",
            Self::Integrity => "integrity",
            Self::Internal => "internal",
            Self::Unknown => "unknown",
        }
    }

    /// The class of a wire spelling. A spelling that is not known is `Unknown`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        [
            Self::Invalid,
            Self::Unsupported,
            Self::MissingInput,
            Self::Unauthenticated,
            Self::Denied,
            Self::NotFound,
            Self::Conflict,
            Self::Stale,
            Self::Refused,
            Self::Unavailable,
            Self::Exhausted,
            Self::Deadline,
            Self::Cancelled,
            Self::Integrity,
            Self::Internal,
        ]
        .into_iter()
        .find(|class| class.as_str() == text)
        .unwrap_or(Self::Unknown)
    }

    /// True for a class that can pass after a second try.
    #[must_use]
    pub fn is_transient(self) -> bool {
        matches!(self, Self::Unavailable | Self::Exhausted)
    }
}

/// The retry class of one native step, from the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RetryClass {
    /// A read. Again after any delivery.
    Read,
    /// A stage by digest. Again, then a readback.
    Idempotent,
    /// A full write without a fence. Never replayed after a possible delivery.
    Replace,
    /// A create. "Already exists" goes to a readback.
    Create,
    /// A commit, a submit, an apply or a task start. Never sent again.
    Once,
    /// A step inside a native transaction before its commit.
    Session,
}

impl RetryClass {
    /// True when a driver can send the exchange again after this delivery.
    #[must_use]
    pub fn driver_may_resend(self, delivery: Delivery) -> bool {
        match delivery {
            Delivery::NotSent => true,
            Delivery::MaybeDelivered => self == Self::Read,
            Delivery::Answered => false,
        }
    }
}

/// What a program can do after a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    /// Do not try again.
    Never,
    /// Read and plan again.
    Refresh,
    /// Try again after the delay.
    AfterDelay(Duration),
    /// An effect is possible: inspect the attempt, never send again.
    InspectAttempt,
    /// A person must act.
    OperatorAction,
}

/// The native facts of a problem, for people and tests only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Native {
    /// The HTTP status.
    pub status: Option<u16>,
    /// The message ID of the device, such as the eight hexadecimal digits of a
    /// tmsh or REST message.
    pub message_id: Option<String>,
    /// The redacted native text.
    pub text: Option<String>,
}

impl Native {
    /// Finds the message ID in native text: eight hexadecimal digits, then a
    /// colon and a severity digit. It reads no meaning from the text.
    #[must_use]
    pub fn message_id_in(text: &str) -> Option<String> {
        let bytes = text.as_bytes();
        (0..bytes.len().saturating_sub(10)).find_map(|start| {
            let id = &bytes[start..start + 8];
            let starts_word = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            (starts_word
                && id.iter().all(u8::is_ascii_hexdigit)
                && bytes[start + 8] == b':'
                && bytes[start + 9].is_ascii_digit())
            .then(|| String::from_utf8_lossy(id).into_owned())
        })
    }
}

/// One failure, with the same fields in every layer and language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// A stable code with a namespace, such as `bigip.lock.held`.
    pub code: String,
    /// The class of the taxonomy.
    pub class: Class,
    /// One redacted line for a person.
    pub message: String,
    /// The advice.
    pub retry: Advice,
    /// The delivery of the last exchange.
    pub delivery: Delivery,
    /// The retry class of the step, where one step failed.
    pub retry_class: Option<RetryClass>,
    /// The operation, such as `adaptor.commit`.
    pub operation: Option<Box<str>>,
    /// The object and field path.
    pub target: Option<Box<str>>,
    /// The native facts.
    pub native: Box<Native>,
    /// The problem of the layer below.
    pub cause: Option<Box<Problem>>,
}

impl Problem {
    /// A problem that was found before anything was sent.
    #[must_use]
    pub fn new(class: Class, code: &str, message: impl Into<String>) -> Self {
        let retry = match class {
            Class::Stale | Class::Conflict => Advice::Refresh,
            Class::Unavailable | Class::Exhausted => Advice::AfterDelay(Duration::from_secs(1)),
            _ => Advice::Never,
        };
        Self {
            code: code.into(),
            class,
            message: message.into(),
            retry,
            delivery: Delivery::NotSent,
            retry_class: None,
            operation: None,
            target: None,
            native: Box::default(),
            cause: None,
        }
    }

    /// Sets the delivery.
    #[must_use]
    pub fn delivered(mut self, delivery: Delivery) -> Self {
        self.delivery = delivery;
        if delivery == Delivery::MaybeDelivered && self.retry_class != Some(RetryClass::Read) {
            self.retry = Advice::InspectAttempt;
        }
        self
    }

    /// Sets the retry class of the step.
    #[must_use]
    pub fn step(mut self, class: RetryClass) -> Self {
        self.retry_class = Some(class);
        self
    }

    /// Sets the operation.
    #[must_use]
    pub fn operation(mut self, operation: &str) -> Self {
        self.operation = Some(operation.into());
        self
    }

    /// Sets the target.
    #[must_use]
    pub fn target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into().into_boxed_str());
        self
    }

    /// Sets the native facts.
    #[must_use]
    pub fn native(mut self, native: Native) -> Self {
        self.native = Box::new(native);
        self
    }

    /// Sets the cause.
    #[must_use]
    pub fn caused_by(mut self, cause: Self) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    /// True when the class and the delivery permit a second try of the same
    /// request. A driver asks this; the adaptor decides by the retry class.
    #[must_use]
    pub fn retryable(&self) -> bool {
        if !self.class.is_transient() && self.class != Class::Unauthenticated {
            return false;
        }
        match self.delivery {
            Delivery::NotSent => true,
            Delivery::MaybeDelivered => {
                matches!(
                    self.retry_class,
                    Some(RetryClass::Read | RetryClass::Idempotent)
                )
            }
            Delivery::Answered => self.class.is_transient(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Problem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}

/// The reference to a durable run, which a program keeps after a doubt.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunRef(pub String);

impl fmt::Display for RunRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An effect was possibly applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InDoubt {
    /// The run that holds the attempt.
    pub run: RunRef,
    /// An opaque reference to the attempt.
    pub attempt: String,
    /// The last cause. It never changes the type of the error.
    pub last_attempt: Problem,
}

/// An object exists, a lock is held, or another run won the fence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The problem.
    pub problem: Problem,
    /// The attempt of a different run that won the fence.
    pub winner: Option<String>,
}

impl Conflict {
    /// The winner, when this is a lost race.
    #[must_use]
    pub fn lost_race(&self) -> Option<&str> {
        self.winner.as_deref()
    }
}

/// Some items failed and others succeeded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partial {
    /// The problem of the whole.
    pub problem: Problem,
    /// Each item with its result: `None` for success.
    pub outcomes: Vec<(String, Option<Error>)>,
}

/// The one public error. A program handles a variant, not a code.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[expect(missing_docs, reason = "each variant is named by its class")]
pub enum Error {
    Invalid(Box<Problem>),
    Unsupported(Box<Problem>),
    MissingInput(Box<Problem>),
    Unauthenticated(Box<Problem>),
    Denied(Box<Problem>),
    NotFound(Box<Problem>),
    Conflict(Box<Conflict>),
    Stale(Box<Problem>),
    Refused(Box<Problem>),
    Unavailable(Box<Problem>),
    Exhausted(Box<Problem>),
    Deadline(Box<Problem>),
    Cancelled(Box<Problem>),
    InDoubt(Box<InDoubt>),
    Partial(Box<Partial>),
    Integrity(Box<Problem>),
    Internal(Box<Problem>),
}

impl Error {
    /// The fields of the error.
    #[must_use]
    pub fn problem(&self) -> &Problem {
        match self {
            Self::Invalid(p)
            | Self::Unsupported(p)
            | Self::MissingInput(p)
            | Self::Unauthenticated(p)
            | Self::Denied(p)
            | Self::NotFound(p)
            | Self::Stale(p)
            | Self::Refused(p)
            | Self::Unavailable(p)
            | Self::Exhausted(p)
            | Self::Deadline(p)
            | Self::Cancelled(p)
            | Self::Integrity(p)
            | Self::Internal(p) => p,
            Self::Conflict(c) => &c.problem,
            Self::InDoubt(d) => &d.last_attempt,
            Self::Partial(p) => &p.problem,
        }
    }

    /// The one retry question. False for an error in doubt, a partial
    /// result, an integrity failure and an internal fault.
    #[must_use]
    pub fn retryable(&self) -> bool {
        match self {
            Self::InDoubt(_) | Self::Partial(_) | Self::Integrity(_) | Self::Internal(_) => false,
            other => other.problem().retryable(),
        }
    }

    /// The run, for an error in doubt.
    #[must_use]
    pub fn run(&self) -> Option<&RunRef> {
        match self {
            Self::InDoubt(doubt) => Some(&doubt.run),
            _ => None,
        }
    }

    /// An error in doubt.
    #[must_use]
    pub fn in_doubt(run: RunRef, attempt: impl Into<String>, last: Problem) -> Self {
        Self::InDoubt(Box::new(InDoubt {
            run,
            attempt: attempt.into(),
            last_attempt: last,
        }))
    }
}

impl From<Problem> for Error {
    fn from(problem: Problem) -> Self {
        let p = Box::new(problem);
        match p.class {
            Class::Invalid => Self::Invalid(p),
            Class::Unsupported => Self::Unsupported(p),
            Class::MissingInput => Self::MissingInput(p),
            Class::Unauthenticated => Self::Unauthenticated(p),
            Class::Denied => Self::Denied(p),
            Class::NotFound => Self::NotFound(p),
            Class::Conflict => Self::Conflict(Box::new(Conflict {
                problem: *p,
                winner: None,
            })),
            Class::Stale => Self::Stale(p),
            Class::Refused => Self::Refused(p),
            Class::Unavailable => Self::Unavailable(p),
            Class::Exhausted => Self::Exhausted(p),
            Class::Deadline => Self::Deadline(p),
            Class::Cancelled => Self::Cancelled(p),
            Class::Integrity => Self::Integrity(p),
            Class::Internal | Class::Unknown => Self::Internal(p),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InDoubt(doubt) => {
                write!(f, "in doubt, run {}: {}", doubt.run, doubt.last_attempt)
            }
            other => write!(f, "{}", other.problem()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.problem()
            .cause
            .as_deref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}

impl From<Error> for std::io::Error {
    fn from(error: Error) -> Self {
        use std::io::ErrorKind as K;
        let kind = match &error {
            Error::Invalid(_) | Error::MissingInput(_) => K::InvalidInput,
            Error::Unsupported(_) => K::Unsupported,
            Error::Unauthenticated(_) | Error::Denied(_) => K::PermissionDenied,
            Error::NotFound(_) => K::NotFound,
            Error::Conflict(_) => K::AlreadyExists,
            Error::Exhausted(_) => K::ResourceBusy,
            Error::Cancelled(_) => K::Interrupted,
            Error::Integrity(_) => K::InvalidData,
            Error::Unavailable(_) => K::ConnectionReset,
            _ => K::Other,
        };
        Self::new(kind, error)
    }
}

/// The public result.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A reference to a secret. It holds no value, so every layer can carry it.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SecretToken(String);

impl SecretToken {
    /// A reference by name.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self(name.into())
    }

    /// The name of the reference.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretToken({})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_doubt_is_never_retryable() {
        let lost = Problem::new(Class::Unavailable, "bigip.transport.reset", "reset")
            .step(RetryClass::Once)
            .delivered(Delivery::MaybeDelivered);
        assert!(!lost.retryable());
        let error = Error::in_doubt(RunRef("r-1".into()), "a-1", lost);
        assert!(!error.retryable());
        assert_eq!(
            std::io::Error::from(error).kind(),
            std::io::ErrorKind::Other
        );
    }

    #[test]
    fn a_read_and_an_unsent_write_are_retryable() {
        let read = Problem::new(Class::Unavailable, "bigip.transport.reset", "reset")
            .step(RetryClass::Read)
            .delivered(Delivery::MaybeDelivered);
        assert!(Error::from(read).retryable());
        let unsent = Problem::new(Class::Unavailable, "bigip.transport.refused", "refused")
            .step(RetryClass::Once);
        assert!(Error::from(unsent).retryable());
        assert!(!Error::from(Problem::new(Class::Refused, "bigip.x", "no")).retryable());
    }

    #[test]
    fn message_id_is_found_without_reading_the_text() {
        let text = "transaction failed:01020066:3: The requested value list exists";
        assert_eq!(Native::message_id_in(text).as_deref(), Some("01020066"));
        assert_eq!(Native::message_id_in("no id here"), None);
        assert_eq!(Class::parse("stale"), Class::Stale);
        assert_eq!(Class::parse("later"), Class::Unknown);
    }
}
