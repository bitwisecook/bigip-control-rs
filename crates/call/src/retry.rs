// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Second tries: the [`RetryPolicy`] of a [`Call`], the record of each try,
//! and the breaker that marks a session unavailable after failures in
//! sequence.
//!
//! The retry class of a step says what a second try may do after each
//! delivery. The policy only narrows it: it sets the number of tries, the
//! delays, and the classes that a driver sends again.

use std::sync::Mutex;
use std::time::Duration;

use crate::clock::{self, Instant};
use crate::{Call, Class, Delivery, Problem, RetryClass};

/// The policy of second tries in a driver.
#[derive(Clone, Debug, PartialEq)]
pub struct RetryPolicy {
    attempts: u32,
    first_delay: Duration,
    factor: f64,
    max_delay: Duration,
    jitter: f64,
    classes: Vec<RetryClass>,
    limit_wait: Duration,
}

impl Default for RetryPolicy {
    /// Three tries, from 50 ms, a factor of 2, at most 2 s, with a jitter of
    /// a fifth. Every class except `once` and `replace`. A read waits at most
    /// 30 s for a limit of requests.
    fn default() -> Self {
        Self {
            attempts: 3,
            first_delay: Duration::from_millis(50),
            factor: 2.0,
            max_delay: Duration::from_secs(2),
            jitter: 0.2,
            classes: vec![
                RetryClass::Read,
                RetryClass::Idempotent,
                RetryClass::Create,
                RetryClass::Session,
            ],
            limit_wait: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    /// The policy with at most this number of tries of one exchange, the
    /// first one included. One means no second try.
    #[must_use]
    pub fn attempts(mut self, attempts: u32) -> Self {
        self.attempts = attempts.max(1);
        self
    }

    /// The policy with these delays: the first, the factor for each further
    /// try, and the maximum.
    #[must_use]
    pub fn delays(mut self, first: Duration, factor: f64, max: Duration) -> Self {
        self.first_delay = first;
        self.factor = if factor.is_finite() {
            factor.max(1.0)
        } else {
            1.0
        };
        self.max_delay = max.max(first);
        self
    }

    /// The policy with this jitter: a fraction from 0 to 1 of each delay.
    #[must_use]
    pub fn jitter(mut self, jitter: f64) -> Self {
        self.jitter = if jitter.is_finite() {
            jitter.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// The policy that sends again only steps of these classes. The class of
    /// a step still decides what a second try may do after each delivery, so
    /// a `once` step goes again only when it was not sent.
    #[must_use]
    pub fn classes(mut self, classes: &[RetryClass]) -> Self {
        self.classes = classes.to_vec();
        self
    }

    /// The policy where a read waits at most this long in all while the device
    /// refuses it for too many requests. Such a refusal does not count as one of
    /// the [`Self::attempts`], but one attempt also means no second try here.
    /// With zero, it is a failure as any other.
    #[must_use]
    pub fn limit_wait(mut self, wait: Duration) -> Self {
        self.limit_wait = wait;
        self
    }

    /// The maximum number of tries.
    #[must_use]
    pub fn max_attempts(&self) -> u32 {
        self.attempts
    }

    /// True when a driver can send a step of this class again.
    #[must_use]
    pub fn permits(&self, class: RetryClass) -> bool {
        self.classes.contains(&class)
    }

    /// The delay before the try after `tries` tries, without jitter.
    #[must_use]
    pub fn base_delay(&self, tries: u32) -> Duration {
        let exponent = i32::try_from(tries.saturating_sub(1)).unwrap_or(i32::MAX);
        let scaled = self.first_delay.as_secs_f64() * self.factor.powi(exponent);
        Duration::from_secs_f64(scaled.min(self.max_delay.as_secs_f64()))
    }

    /// The delay before the try after `tries` tries, with jitter.
    #[must_use]
    pub fn delay(&self, tries: u32) -> Duration {
        self.spread(self.base_delay(tries), tries)
    }

    /// The delay after this number of refusals for too many requests: from 1 s,
    /// a factor of 2, at most 8 s, with jitter.
    fn limited_delay(&self, refusals: u32) -> Duration {
        let base = Duration::from_secs(1 << refusals.saturating_sub(1).min(3));
        self.spread(base, refusals)
    }

    fn spread(&self, base: Duration, tries: u32) -> Duration {
        let base = base.as_secs_f64();
        // A spread of ±jitter around the delay, from the hash of a random
        // state: no generator crate for one number.
        let spread = {
            use std::hash::{BuildHasher, Hasher};
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u32(tries);
            #[expect(clippy::cast_precision_loss, reason = "a fraction for jitter")]
            let unit = (hasher.finish() % 10_000) as f64 / 10_000.0;
            (unit * 2.0 - 1.0) * self.jitter
        };
        Duration::from_secs_f64((base * (1.0 + spread)).max(0.0))
    }
}

/// One try of an exchange that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Try {
    /// Milliseconds since 1970 when the try failed.
    pub at: u64,
    /// The class of its failure.
    pub class: Class,
    /// Its delivery.
    pub delivery: Delivery,
    /// The code of its failure.
    pub code: String,
}

fn now_ms() -> u64 {
    u64::try_from(clock::since_epoch().as_millis()).unwrap_or(u64::MAX)
}

/// The most second tries of a read after refusals for too many requests. A
/// device can ask for a delay of zero.
const MOST_REFUSALS: u32 = 10;

/// The tries of one exchange in a driver.
#[derive(Debug)]
pub struct Retrying<'a> {
    call: &'a Call,
    class: RetryClass,
    tries: Vec<Try>,
    /// The refusals for too many requests in `tries`, and the wait after them.
    limited: (u32, Duration),
}

impl<'a> Retrying<'a> {
    /// The tries of one step of this class.
    #[must_use]
    pub fn new(call: &'a Call, class: RetryClass) -> Self {
        Self {
            call,
            class,
            tries: Vec::new(),
            limited: (0, Duration::ZERO),
        }
    }

    /// The number of failed tries.
    #[must_use]
    pub fn failed(&self) -> usize {
        self.tries.len()
    }

    /// Records a failed try. True, after the wait, when the driver can send
    /// the exchange again: the class permits it after the delivery, the
    /// policy permits the class and has a try left, and the wait ends
    /// before the deadline. `hint` is a delay that the device gave.
    pub fn again(&mut self, problem: &Problem, hint: Option<Duration>) -> bool {
        self.again_as(problem, problem.delivery, hint)
    }

    /// As [`Self::again`], for a reply that proves that the device did not
    /// act on the request, such as an expired token: it goes again as
    /// `not-sent`.
    pub fn again_not_acted(&mut self, problem: &Problem, hint: Option<Duration>) -> bool {
        self.again_as(problem, Delivery::NotSent, hint)
    }

    /// As [`Self::again`], for a refusal for too many requests. Only a read goes
    /// again, because no one has shown that the device never acts on a request
    /// that it refuses so. The waits grow to 8 s, or `hint` sets them, until
    /// [`RetryPolicy::limit_wait`].
    pub fn again_limited(&mut self, problem: &Problem, hint: Option<Duration>) -> bool {
        let policy = self.call.retry_policy();
        if self.class != RetryClass::Read {
            return self.again_as(problem, Delivery::Answered, hint);
        }
        if policy.limit_wait.is_zero() {
            return self.again_as(problem, Delivery::NotSent, hint);
        }
        self.record(problem);
        let (refusals, waited) = self.limited;
        let refusals = refusals + 1;
        let wait = hint.unwrap_or_else(|| policy.limited_delay(refusals));
        let waited = waited.saturating_add(wait);
        self.limited = (refusals, waited);
        if policy.max_attempts() == 1
            || !policy.permits(self.class)
            || refusals > MOST_REFUSALS
            || waited > policy.limit_wait
        {
            return false;
        }
        self.wait(wait)
    }

    fn record(&mut self, problem: &Problem) {
        self.tries.push(Try {
            at: now_ms(),
            class: problem.class,
            delivery: problem.delivery,
            code: problem.code.clone(),
        });
    }

    /// Waits, unless the deadline comes first. A browser cannot wait, so the
    /// problem of the last try then ends the step.
    fn wait(&self, wait: Duration) -> bool {
        if self.call.remaining().is_some_and(|left| left <= wait) {
            return false;
        }
        self.call.sleep(wait).is_ok() && self.call.check().is_ok()
    }

    fn again_as(&mut self, problem: &Problem, delivery: Delivery, hint: Option<Duration>) -> bool {
        self.record(problem);
        let policy = self.call.retry_policy();
        let tries = u32::try_from(self.tries.len()).unwrap_or(u32::MAX) - self.limited.0;
        // Another try gets the same certificate or the same wrong content. Another
        // login with a refused password can lock the account.
        if matches!(problem.class, Class::Integrity | Class::Unauthenticated)
            || tries >= policy.max_attempts()
            || !policy.permits(self.class)
            || !self.class.driver_may_resend(delivery)
        {
            return false;
        }
        self.wait(hint.unwrap_or_else(|| policy.delay(tries)))
    }

    /// The problem of the last try, with the class of the step and every
    /// try.
    #[must_use]
    pub fn fail(self, problem: Problem) -> Problem {
        let mut problem = problem.step(self.class);
        problem.native.attempts = self.tries;
        problem
    }
}

/// Marks a session unavailable after failures in sequence: calls then fail
/// at once, for a time, with the delivery `not-sent`.
#[derive(Debug)]
pub struct Breaker {
    limit: u32,
    pause: Duration,
    state: Mutex<(u32, Option<Instant>)>,
}

impl Default for Breaker {
    /// Five failures in sequence, then ten seconds.
    fn default() -> Self {
        Self::new(5, Duration::from_secs(10))
    }
}

impl Breaker {
    /// A breaker that opens after `limit` failures in sequence, for `pause`.
    #[must_use]
    pub fn new(limit: u32, pause: Duration) -> Self {
        Self {
            limit: limit.max(1),
            pause,
            state: Mutex::new((0, None)),
        }
    }

    /// Fails at once while the session is marked unavailable.
    ///
    /// # Errors
    /// `unavailable`, `bigip.session.unavailable`, not sent.
    pub fn check(&self) -> Result<(), Problem> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.1 {
            Some(until) if Instant::now() < until => Err(Problem::new(
                Class::Unavailable,
                "bigip.session.unavailable",
                "the session failed too many times in sequence; it is paused",
            )
            .delivered(Delivery::NotSent)),
            Some(_) => {
                // The pause ended: one call can try again.
                *state = (self.limit - 1, None);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Records the result of one exchange: a failure of the class
    /// `unavailable`, or any other result.
    pub fn record(&self, unavailable: bool) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if unavailable {
            state.0 += 1;
            if state.0 >= self.limit {
                state.1 = Instant::now().checked_add(self.pause);
            }
        } else {
            *state = (0, None);
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]
mod tests {
    use super::*;

    fn lost() -> Problem {
        Problem::new(Class::Unavailable, "bigip.transport.lost", "lost")
            .delivered(Delivery::MaybeDelivered)
    }

    fn refused() -> Problem {
        Problem::new(Class::Unavailable, "bigip.transport.refused", "refused")
            .delivered(Delivery::NotSent)
    }

    fn quick() -> Call {
        Call::new().retry(RetryPolicy::default().delays(Duration::ZERO, 1.0, Duration::ZERO))
    }

    #[test]
    fn a_read_goes_again_after_a_lost_reply_and_a_once_step_never() {
        let call = quick();
        let mut read = Retrying::new(&call, RetryClass::Read);
        assert!(read.again(&lost(), None));
        assert!(read.again(&lost(), None));
        assert!(!read.again(&lost(), None), "three tries at most");
        let problem = read.fail(lost());
        assert_eq!(problem.native.attempts.len(), 3);
        assert_eq!(problem.retry_class, Some(RetryClass::Read));
        let mut once = Retrying::new(&call, RetryClass::Once);
        assert!(!once.again(&lost(), None));
        assert!(!once.again(&refused(), None), "the policy leaves out once");
    }

    #[test]
    fn a_refused_certificate_gets_one_try() {
        let call = quick();
        let mut read = Retrying::new(&call, RetryClass::Read);
        let refused = Problem::new(Class::Integrity, "bigip.transport.certificate", "refused")
            .delivered(Delivery::NotSent);
        assert!(!read.again(&refused, None));
        assert_eq!(read.fail(refused).native.attempts.len(), 1);
    }

    #[test]
    fn a_caller_can_let_a_step_that_was_not_sent_go_again() {
        let call = quick().retry(
            RetryPolicy::default()
                .delays(Duration::ZERO, 1.0, Duration::ZERO)
                .classes(&[RetryClass::Once]),
        );
        let mut once = Retrying::new(&call, RetryClass::Once);
        assert!(once.again(&refused(), None));
        assert!(
            !once.again(&lost(), None),
            "never after a possible delivery"
        );
        let mut replace = Retrying::new(&call, RetryClass::Replace);
        assert!(!replace.again(&refused(), None));
    }

    #[test]
    fn only_a_read_waits_for_a_limit_of_requests() {
        let limited = Problem::new(Class::Exhausted, "bigip.rest.429", "too many")
            .delivered(Delivery::Answered);
        let hint = Some(Duration::from_millis(10));
        let policy = RetryPolicy::default().limit_wait(Duration::from_millis(45));
        let call = quick().retry(policy.clone());
        let mut read = Retrying::new(&call, RetryClass::Read);
        // More than the three tries of the policy, and not more than 45 ms.
        for _ in 0..4 {
            assert!(read.again_limited(&limited, hint));
        }
        assert!(!read.again_limited(&limited, hint));
        assert_eq!(read.fail(limited.clone()).native.attempts.len(), 5);

        for class in [
            RetryClass::Once,
            RetryClass::Replace,
            RetryClass::Create,
            RetryClass::Idempotent,
        ] {
            let mut write = Retrying::new(&call, class);
            assert!(!write.again_limited(&limited, hint));
        }
        let call = quick().retry(policy.attempts(1));
        assert!(!Retrying::new(&call, RetryClass::Read).again_limited(&limited, hint));
        let call = Call::within(Duration::from_millis(500));
        let start = Instant::now();
        // The first wait is about 1 s, so the deadline comes first.
        assert!(!Retrying::new(&call, RetryClass::Read).again_limited(&limited, None));
        assert!(start.elapsed() < Duration::from_millis(400));
    }

    #[test]
    fn a_refusal_for_too_many_requests_is_not_one_of_the_attempts() {
        let limited = Problem::new(Class::Exhausted, "bigip.rest.429", "too many");
        let call = quick();
        let mut read = Retrying::new(&call, RetryClass::Read);
        for _ in 0..3 {
            assert!(read.again_limited(&limited, Some(Duration::ZERO)));
        }
        assert!(read.again(&lost(), None));
        assert!(read.again(&lost(), None));
        assert!(!read.again(&lost(), None));
        // A device that always asks for no delay does not get requests for ever.
        let mut read = Retrying::new(&call, RetryClass::Read);
        let tries = (0..100).take_while(|_| read.again_limited(&limited, Some(Duration::ZERO)));
        assert_eq!(tries.count(), 10);
    }

    #[test]
    fn a_refused_login_does_not_go_again() {
        let refused = Problem::new(Class::Unauthenticated, "bigip.transport.ssh", "refused");
        assert_eq!(refused.delivery, Delivery::NotSent);
        assert!(!refused.retryable());
        for class in [RetryClass::Read, RetryClass::Once] {
            assert!(!Retrying::new(&quick(), class).again(&refused, None));
        }
    }

    #[test]
    fn a_wait_never_passes_the_deadline() {
        let call = Call::within(Duration::from_millis(20)).retry(RetryPolicy::default().delays(
            Duration::from_secs(1),
            2.0,
            Duration::from_secs(4),
        ));
        let mut read = Retrying::new(&call, RetryClass::Read);
        let start = Instant::now();
        assert!(!read.again(&lost(), None));
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn delays_grow_to_the_maximum() {
        let policy = RetryPolicy::default().delays(
            Duration::from_millis(100),
            2.0,
            Duration::from_millis(300),
        );
        assert_eq!(policy.base_delay(1), Duration::from_millis(100));
        assert_eq!(policy.base_delay(2), Duration::from_millis(200));
        assert_eq!(policy.base_delay(5), Duration::from_millis(300));
        let jittered = policy.delay(1);
        assert!(jittered >= Duration::from_millis(80) && jittered <= Duration::from_millis(120));
    }

    #[test]
    fn the_breaker_opens_after_failures_in_sequence() {
        let breaker = Breaker::new(2, Duration::from_millis(30));
        breaker.record(true);
        assert!(breaker.check().is_ok());
        breaker.record(true);
        let paused = breaker.check().unwrap_err();
        assert_eq!(paused.code, "bigip.session.unavailable");
        assert_eq!(paused.delivery, Delivery::NotSent);
        std::thread::sleep(Duration::from_millis(40));
        assert!(breaker.check().is_ok(), "one call can try after the pause");
        breaker.record(false);
        breaker.record(true);
        assert!(breaker.check().is_ok(), "a success resets the count");
    }
}
