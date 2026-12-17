// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The bounded pool that runs the blocking drivers for the async form. A
//! cancelled wait drops its future; the work keeps its place until it ends.

use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Waker};

type Job = Box<dyn FnOnce() + Send>;

/// The number of threads of the pool.
pub const THREADS: usize = 8;

fn sender() -> &'static Mutex<Sender<Job>> {
    static POOL: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (send, receive) = channel::<Job>();
        let receive = Arc::new(Mutex::new(receive));
        for index in 0..THREADS {
            let receive = Arc::clone(&receive);
            std::thread::Builder::new()
                .name(format!("bigip-pool-{index}"))
                .spawn(move || {
                    loop {
                        let job = match receive.lock() {
                            Ok(guard) => guard.recv(),
                            Err(_) => return,
                        };
                        match job {
                            Ok(job) => job(),
                            Err(_) => return,
                        }
                    }
                })
                .ok();
        }
        Mutex::new(send)
    })
}

struct Slot<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

/// The result of work on the pool.
pub struct Work<T>(Arc<Mutex<Slot<T>>>);

impl<T> std::fmt::Debug for Work<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Work")
    }
}

impl<T> Future for Work<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let Ok(mut slot) = self.0.lock() else {
            return Poll::Pending;
        };
        if let Some(value) = slot.value.take() {
            return Poll::Ready(value);
        }
        slot.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Runs blocking work on the pool.
pub fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Work<T> {
    let slot = Arc::new(Mutex::new(Slot {
        value: None,
        waker: None,
    }));
    let done = Arc::clone(&slot);
    let job: Job = Box::new(move || {
        let value = work();
        if let Ok(mut slot) = done.lock() {
            slot.value = Some(value);
            if let Some(waker) = slot.waker.take() {
                waker.wake();
            }
        }
    });
    if let Ok(send) = sender().lock() {
        let _ = send.send(job);
    }
    Work(slot)
}
