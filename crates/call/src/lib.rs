// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The types that every layer shares, below the transports.
//!
//! A [`Call`] goes down through every layer with its deadline and its
//! cancellation. A failure is a [`Problem`] with a stable code, a [`Class`] and
//! the [`Delivery`] that the transport reported. The public [`Error`] is the one
//! taxonomy, and [`Error::retryable`] is the one retry question.

pub mod clock;
pub mod credential;
mod identity;
mod report;
pub mod retry;
pub mod secret;

pub use identity::DeviceIdentity;
pub use report::Report;
pub use retry::{Breaker, RetryPolicy, Retrying, Try};

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use self::clock::Instant;

/// Checks the standard hyphenated spelling of a UUID.
#[must_use]
pub fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(offset, byte)| match offset {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// The budget of one call: a deadline, a cancellation and the policy of
/// second tries.
#[derive(Clone, Debug, Default)]
pub struct Call {
    deadline: Option<Instant>,
    cancelled: Arc<AtomicBool>,
    forbid_irreversible: bool,
    exchange: Option<Duration>,
    retry: Arc<RetryPolicy>,
    kept: Option<Kept>,
}

/// The kept answers that a call accepts.
#[derive(Clone, Debug)]
struct Kept {
    limit: Duration,
    oldest: Arc<Mutex<Option<clock::Moment>>>,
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
            ..Self::default()
        }
    }

    /// The call with this policy of second tries. The retry class of each
    /// step still decides what a second try may do after each delivery.
    #[must_use]
    pub fn retry(mut self, policy: RetryPolicy) -> Self {
        self.retry = Arc::new(policy);
        self
    }

    /// The policy of second tries.
    #[must_use]
    pub fn retry_policy(&self) -> &RetryPolicy {
        &self.retry
    }

    /// Waits for a time, or less when the call is cancelled or its deadline
    /// comes first.
    ///
    /// # Errors
    /// `unsupported`, `bigip.call.no-wait`, in a browser, which cannot wait. A
    /// loop must end then.
    pub fn sleep(&self, time: Duration) -> Result<(), Problem> {
        let end = Instant::now() + time;
        let end = self.deadline.map_or(end, |deadline| deadline.min(end));
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.cancelled.load(Ordering::SeqCst) {
                return Ok(());
            }
            clock::sleep(left.min(Duration::from_millis(20)))?;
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

    /// The call, which accepts an answer that a cache read less than this time
    /// ago. With zero, the device answers now, and a cache keeps the answer.
    /// Every other call goes past each cache. It has its own
    /// [`Self::oldest_answer`], and shares the cancellation.
    #[must_use]
    pub fn accept_kept(&self, limit: Duration) -> Self {
        Self {
            kept: Some(Kept {
                limit,
                oldest: Arc::default(),
            }),
            ..self.clone()
        }
    }

    /// The call without [`Self::accept_kept`]: the device answers.
    #[must_use]
    pub fn fresh(&self) -> Self {
        Self {
            kept: None,
            ..self.clone()
        }
    }

    /// The limit of [`Self::accept_kept`], or `None` for a call that goes past
    /// each cache.
    #[must_use]
    pub fn accepts_kept(&self) -> Option<Duration> {
        self.kept.as_ref().map(|kept| kept.limit)
    }

    /// Records when the read of an answer started. A cache calls it.
    pub fn answered_from(&self, read: clock::Moment) {
        if let Some(kept) = &self.kept {
            let mut oldest = kept.oldest.lock().unwrap_or_else(PoisonError::into_inner);
            *oldest = Some(oldest.map_or(read, |oldest| oldest.earlier(read)));
        }
    }

    /// The start of the oldest read that a cache gave to this call.
    #[must_use]
    pub fn oldest_answer(&self) -> Option<clock::Moment> {
        let kept = self.kept.as_ref()?;
        *kept.oldest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The time that is left, if the call has a deadline.
    #[must_use]
    pub fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    /// This call, with this time as its limit if it has no deadline.
    #[must_use]
    pub fn or_within(&self, limit: Duration) -> Self {
        let mut call = self.clone();
        call.deadline = call.deadline.or_else(|| Instant::now().checked_add(limit));
        call
    }

    /// Shortens the deadline while retaining cancellation and the other call policies.
    #[must_use]
    pub fn capped_within(&self, limit: Duration) -> Self {
        let mut call = self.clone();
        if let Some(cap) = Instant::now().checked_add(limit) {
            call.deadline = Some(call.deadline.map_or(cap, |existing| existing.min(cap)));
        }
        call
    }

    /// The call with its policies, but without the deadline and the
    /// cancellation of the caller. It is for work that must not stop half-way,
    /// after the caller's wait ended.
    #[must_use]
    pub fn detached(&self) -> Self {
        Self {
            deadline: None,
            cancelled: Arc::default(),
            ..self.clone()
        }
    }

    /// This call, with a longer limit for one exchange. It is for a command
    /// that the device answers only when it is ready, such as a save.
    #[must_use]
    pub fn long_exchange(mut self, limit: Duration) -> Self {
        self.exchange = Some(limit);
        self
    }

    /// The longer limit of one exchange, but not more than the time that is
    /// left. A transport takes the larger of this and its own limit.
    #[must_use]
    pub fn exchange_limit(&self) -> Option<Duration> {
        let limit = self.exchange?;
        Some(self.remaining().map_or(limit, |left| left.min(limit)))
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
    /// Every class.
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::Idempotent,
        Self::Replace,
        Self::Create,
        Self::Once,
        Self::Session,
    ];

    /// The spelling in the catalogue.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Idempotent => "idempotent",
            Self::Replace => "replace",
            Self::Create => "create",
            Self::Once => "once",
            Self::Session => "session",
        }
    }

    /// The class of a spelling in the catalogue.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.as_str() == text)
    }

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

/// One native step of a driver or the adaptor, with its retry class. The
/// error part of the catalogue gives the class of each step, and a test of
/// the adaptor checks that each [`Step`] in the code agrees with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    /// The ID in the catalogue, such as `rest:transaction-commit`.
    pub id: &'static str,
    /// The retry class.
    pub class: RetryClass,
}

impl Step {
    /// A step.
    #[must_use]
    pub const fn new(id: &'static str, class: RetryClass) -> Self {
        Self { id, class }
    }
}

/// Gives a native problem the code and the class that the catalogue gives its
/// native message ID. A driver calls it on each native error; the adaptor
/// gives the one that reads the catalogue.
pub type Classifier = fn(&mut Problem);

/// The classifier that changes nothing.
pub fn unclassified(_: &mut Problem) {}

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
    /// The POSIX name of the network error of this host, such as
    /// `ECONNREFUSED`, when the transport had one.
    pub os_error: Option<Box<str>>,
    /// Each failed try of the exchange, with its time, class and delivery.
    pub attempts: Vec<Try>,
    /// The device: its authority.
    pub device: Option<Box<str>>,
    /// The layer and the driver, such as `driver:rest`.
    pub source: Option<Box<str>>,
}

/// The network errors that a problem names.
const OS_ERRORS: [(std::io::ErrorKind, &str); 9] = {
    use std::io::ErrorKind as K;
    [
        (K::ConnectionRefused, "ECONNREFUSED"),
        (K::ConnectionReset, "ECONNRESET"),
        (K::ConnectionAborted, "ECONNABORTED"),
        (K::BrokenPipe, "EPIPE"),
        (K::TimedOut, "ETIMEDOUT"),
        (K::HostUnreachable, "EHOSTUNREACH"),
        (K::NetworkUnreachable, "ENETUNREACH"),
        (K::NetworkDown, "ENETDOWN"),
        (K::AddrNotAvailable, "EADDRNOTAVAIL"),
    ]
};

impl Native {
    /// The POSIX name of a network error, such as `ECONNREFUSED`. It is the
    /// same on each operating system. `None` for another error, such as a name
    /// without an address.
    #[must_use]
    pub fn os_error_name(kind: std::io::ErrorKind) -> Option<&'static str> {
        let found = OS_ERRORS.iter().find(|(one, _)| *one == kind);
        found.map(|(_, name)| *name)
    }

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

    /// Sets the network error, if the kind is one.
    #[must_use]
    pub fn os_error(mut self, kind: std::io::ErrorKind) -> Self {
        self.native.os_error = Native::os_error_name(kind).map(Into::into);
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
        let before = std::mem::take(&mut *self.native);
        self.native = Box::new(Native {
            attempts: if native.attempts.is_empty() {
                before.attempts
            } else {
                native.attempts
            },
            device: native.device.or(before.device),
            source: native.source.or(before.source),
            os_error: native.os_error.or(before.os_error),
            ..native
        });
        self
    }

    /// Sets the device, unless the problem already names one.
    #[must_use]
    pub fn device(mut self, authority: &str) -> Self {
        if self.native.device.is_none() {
            self.native.device = Some(authority.into());
        }
        self
    }

    /// Sets the source, unless the problem already names one.
    #[must_use]
    pub fn source(mut self, source: &str) -> Self {
        if self.native.source.is_none() {
            self.native.source = Some(source.into());
        }
        self
    }

    /// Sets the cause.
    #[must_use]
    pub fn caused_by(mut self, cause: Self) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    /// True when the class and the delivery permit a second try of the same
    /// request. A refused login is not retryable, because the appliance can
    /// lock the account. A driver asks this; the adaptor decides by the retry class.
    #[must_use]
    pub fn retryable(&self) -> bool {
        if !self.class.is_transient() {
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

/// The longest native text in the message of a problem.
const EXPLAINED: usize = 500;

impl Problem {
    /// The message, then the [text of the device](Self::device_text), when the
    /// message does not have it.
    #[must_use]
    pub fn explained(&self) -> String {
        let text = self.device_text();
        if text.is_empty() || self.message.contains(&text) {
            return self.message.clone();
        }
        format!("{}: {text}", self.message)
    }

    /// The text of the device in one line, of a limited length. A layer that
    /// sent a secret removes the text, and this also hides a secret that the
    /// device encrypted.
    #[must_use]
    pub fn device_text(&self) -> String {
        let words = self.native.text.as_deref().unwrap_or_default();
        let words = words.split_whitespace().map(|word| {
            word.find("$M$").map_or_else(
                || word.into(),
                |start| format!("{}<secret>", &word[..start]),
            )
        });
        let text = words.collect::<Vec<_>>().join(" ");
        let shown: String = text.chars().take(EXPLAINED).collect();
        let more = if shown.len() < text.len() { "…" } else { "" };
        shown + more
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.explained())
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

/// The device examined a change and refused it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The problem, with the message ID of the device in its native facts.
    pub problem: Problem,
    /// The step that the device refused: the object and field path.
    pub step: Option<String>,
}

impl Refused {
    /// The message ID of the device.
    #[must_use]
    pub fn message_id(&self) -> Option<&str> {
        self.problem.native.message_id.as_deref()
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
    Refused(Box<Refused>),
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
    /// The fields of the error. For [`Self::InDoubt`], this describes the
    /// last attempt. Match the error variant before choosing what to do.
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
            | Self::Unavailable(p)
            | Self::Exhausted(p)
            | Self::Deadline(p)
            | Self::Cancelled(p)
            | Self::Integrity(p)
            | Self::Internal(p) => p,
            Self::Conflict(c) => &c.problem,
            Self::Refused(r) => &r.problem,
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

    /// The recorded run reference in [`Self::InDoubt`]. Use that ID and
    /// the same journal to reopen the run. If a caller wait ends with
    /// another error, look for the run on the transaction.
    ///
    /// See [inspect or continue a run](../../crates/control/docs/errors-and-recovery.html#inspect-or-continue-a-run).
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
            Class::Refused => Self::Refused(Box::new(Refused {
                step: p.target.as_deref().map(str::to_owned),
                problem: *p,
            })),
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
        let named = |p: &Problem| {
            let name = p.native.os_error.as_deref()?;
            let found = OS_ERRORS.iter().find(|(_, one)| *one == name);
            found.map(|(kind, _)| *kind)
        };
        let kind = match &error {
            // A property that the view did not load: the fact is not found.
            Error::Invalid(p) if p.code == "bigip.view.not-loaded" => K::NotFound,
            Error::Invalid(_) | Error::MissingInput(_) => K::InvalidInput,
            Error::Unsupported(_) => K::Unsupported,
            Error::Unauthenticated(_) | Error::Denied(_) => K::PermissionDenied,
            Error::NotFound(_) => K::NotFound,
            Error::Conflict(_) => K::AlreadyExists,
            // A limit of tokens, sessions or requests is a quota.
            Error::Exhausted(p) if p.code.contains("limit") => K::QuotaExceeded,
            Error::Exhausted(_) => K::ResourceBusy,
            Error::Cancelled(_) => K::Interrupted,
            Error::Integrity(_) => K::InvalidData,
            // The kind of the cause: the transport names it, or its code does.
            Error::Unavailable(p) if let Some(kind) = named(p) => kind,
            Error::Unavailable(p) if p.code.ends_with(".refused") => K::ConnectionRefused,
            Error::Unavailable(p) if p.code.ends_with(".no-reply") => K::TimedOut,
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
    fn a_message_has_the_text_of_the_device_without_an_encrypted_secret() {
        let problem = |text: &str| {
            Problem::new(Class::Refused, "bigip.rest.400", "the device replied 400").native(
                Native {
                    text: Some(text.into()),
                    ..Native::default()
                },
            )
        };
        assert_eq!(
            problem("01070734:3: bad\n value \"$M$ab$cd\"").to_string(),
            "bigip.rest.400: the device replied 400: 01070734:3: bad value \"<secret>"
        );
        assert_eq!(problem(" ").explained(), "the device replied 400");
        assert_eq!(problem("replied 400").explained(), "the device replied 400");
        let long = problem(&"é".repeat(600)).explained();
        assert!(long.ends_with('…') && long.chars().count() < 530);
    }

    #[test]
    fn a_detached_call_keeps_the_policies_and_not_the_limit() {
        let caller = Call::within(Duration::ZERO).forbid_irreversible();
        caller.cancel();
        let detached = caller.detached();
        assert!(caller.check().is_err() && detached.check().is_ok());
        assert!(detached.forbids_irreversible());
    }

    #[test]
    fn a_limit_for_a_call_without_a_deadline_keeps_an_earlier_one() {
        let hour = Duration::from_secs(3600);
        let call = Call::new();
        let limited = call.or_within(hour);
        assert!(limited.remaining().is_some_and(|left| left <= hour));
        call.cancel();
        assert!(limited.check().is_err());
        let short = Call::within(Duration::from_secs(5)).or_within(hour);
        assert!(
            short
                .remaining()
                .is_some_and(|left| left <= Duration::from_secs(5))
        );
    }

    #[test]
    fn a_call_cap_preserves_the_earlier_deadline_and_cancellation() {
        let parent = Call::within(Duration::from_secs(300));
        let short = parent.capped_within(Duration::from_secs(5));
        assert!(short.deadline < parent.deadline);
        assert_eq!(
            parent.capped_within(Duration::from_secs(600)).deadline,
            parent.deadline
        );
        assert!(Call::new().capped_within(Duration::ZERO).check().is_err());
        parent.cancel();
        assert_eq!(short.check().unwrap_err().code, "bigip.call.cancelled");
    }

    #[test]
    fn a_long_exchange_ends_with_the_call() {
        let minutes = Duration::from_mins(10);
        assert_eq!(Call::new().exchange_limit(), None);
        let call = Call::new().long_exchange(minutes);
        assert_eq!(call.exchange_limit(), Some(minutes));
        let short = Call::within(Duration::from_secs(40)).long_exchange(minutes);
        assert!(
            short
                .exchange_limit()
                .is_some_and(|limit| limit <= Duration::from_secs(40))
        );
    }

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
