// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The logout: a [`Session`](crate::session::Session) gives the token of its
//! login back.
//!
//! Each logout runs in a thread of its own. So the limit of the wait holds for
//! each exchange, also one that keeps no deadline, and a drop in an async
//! runtime starts no second runtime. A logout gives no error: a token that the
//! device keeps expires there.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;

use bigip_call::clock::Instant;

/// The longest wait for logouts.
pub const LIMIT: Duration = Duration::from_secs(2);

static BACKGROUND: AtomicBool = AtomicBool::new(false);
static RUNNING: Mutex<usize> = Mutex::new(0);
static ENDED: Condvar = Condvar::new();
/// What logged in and still exists.
static OPEN: Mutex<Vec<Weak<dyn Close>>> = Mutex::new(Vec::new());

/// Something that can give its tokens back.
pub(crate) trait Close: Send + Sync {
    fn close(&self);
}

/// Remembers it for [`exit`].
pub(crate) fn keep<T: Close + 'static>(session: &Arc<T>) {
    let session: Weak<dyn Close> = Arc::downgrade(session) as Weak<dyn Close>;
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|other| other.strong_count() > 0 && !other.ptr_eq(&session));
    open.push(session);
}

thread_local! {
    /// The logouts that [`together`] waits for.
    static GROUP: RefCell<Option<Vec<Receiver<()>>>> = const { RefCell::new(None) };
}

/// Makes each drop and close of this process return without a wait, for a
/// binding whose garbage collector drops the handles. The binding calls
/// [`exit`] when the process ends.
pub fn in_background() {
    BACKGROUND.store(true, Ordering::Relaxed);
}

/// Waits until each logout of this process ended, for at most [`LIMIT`].
pub fn wait() {
    let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = ENDED.wait_timeout_while(running, LIMIT, |running| *running > 0);
}

/// Closes each session that is still open, and waits as [`wait`]. Call it when
/// the process ends: a garbage collector keeps handles until then.
pub fn exit() {
    let open: Vec<_> = OPEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    together(|| open.iter().for_each(|session| session.close()));
    wait();
}

/// Runs work that drops or closes sessions, and waits one time for all their
/// logouts.
pub fn together<T>(work: impl FnOnce() -> T) -> T {
    let outer = GROUP.try_with(|group| {
        let mut group = group.borrow_mut();
        let outer = group.is_none();
        group.get_or_insert_default();
        outer
    });
    let _group = Group(outer.unwrap_or(false));
    work()
}

struct Group(bool);

impl Drop for Group {
    fn drop(&mut self) {
        if self.0
            && let Ok(Some(logouts)) = GROUP.try_with(RefCell::take)
        {
            settle(&logouts);
        }
    }
}

fn settle(logouts: &[Receiver<()>]) {
    // A browser has no clock here, and no logout either.
    if logouts.is_empty() || BACKGROUND.load(Ordering::Relaxed) {
        return;
    }
    let end = Instant::now() + LIMIT;
    for logout in logouts {
        // The sender goes away when the thread ends.
        let _ = logout.recv_timeout(end.saturating_duration_since(Instant::now()));
    }
}

/// One logout that runs, or that a request holds up. Its drop counts it out,
/// also after a panic.
pub(crate) struct Running;

impl Running {
    pub(crate) fn new() -> Self {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        ENDED.notify_all();
    }
}

pub(crate) fn start(logout: impl FnOnce() + Send + 'static) {
    let running = Running::new();
    let (sender, ended) = channel::<()>();
    let thread = std::thread::Builder::new()
        .name("bigip-logout".into())
        .spawn(move || {
            let _held = (sender, running);
            logout();
        });
    if thread.is_err() {
        return;
    }
    let mut ended = Some(ended);
    let _ = GROUP.try_with(|group| {
        if let Some(group) = group.borrow_mut().as_mut() {
            group.extend(ended.take());
        }
    });
    if let Some(ended) = ended {
        settle(&[ended]);
    }
}
