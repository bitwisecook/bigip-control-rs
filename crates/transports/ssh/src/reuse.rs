// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One login for several reads.
//!
//! A login costs more than a read, and one commit has more than 20 reads. A
//! read thus leaves its connection for the next exchange. An exchange that can
//! change the device does not, so the readback of a change is on a new
//! connection, with the password and the role that the account has then.

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use bigip_call::clock::Instant;
use bigip_call::{Call, Problem};
use russh::client::Msg;
use russh::{Channel, Disconnect};
use tokio::runtime::Runtime;

use super::{Deadline, Login, Session, SshError, connect_with, has_tmsh_login, limit, problem};

/// How long a connection with no exchange stays open.
const IDLE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// How long after its login a connection takes a new exchange. A password that
/// changed or an account that was removed has no effect before this.
const AGE: Duration = Duration::from_secs(60);
/// How long a kept connection has to open a channel. After this it is dead.
const OPEN: Duration = Duration::from_secs(5);

/// A connection after its login, with the runtime that drives it.
pub(super) struct Open {
    /// `None` only during the drop.
    parts: Option<(Runtime, Session)>,
    /// The login shell is tmsh.
    pub(super) tmsh: bool,
    process: u32,
    login: Instant,
    used: Instant,
}

impl Open {
    /// Connects, logs in and finds the login shell.
    pub(super) fn new(to: &Login<'_>, call: &Call) -> Result<(Self, Deadline), Problem> {
        let deadline = Deadline::after(limit(call));
        let login = Instant::now();
        let work = || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let (session, tmsh) = runtime.block_on(deadline.apply(async {
                let session = connect_with(to).await?;
                let tmsh = has_tmsh_login(&session).await?;
                Ok((session, tmsh))
            }))?;
            Ok(Self {
                parts: Some((runtime, session)),
                tmsh,
                process: std::process::id(),
                login,
                used: login,
            })
        };
        let open = work().map_err(|error: SshError| problem(&error, false))?;
        Ok((open, deadline))
    }

    /// Runs `work` on the connection.
    pub(super) fn block_on<T>(
        &self,
        deadline: Deadline,
        work: impl AsyncFnOnce(&Session) -> Result<T, SshError>,
    ) -> Result<T, SshError> {
        let (runtime, session) = self.parts.as_ref().expect("the connection is open");
        runtime.block_on(deadline.apply(work(session)))
    }

    pub(super) fn channel(&self, deadline: Deadline) -> Result<Channel<Msg>, SshError> {
        self.block_on(deadline, async |session| {
            Ok(session.channel_open_session().await?)
        })
    }

    /// Tells the device that the connection ends.
    fn close(self) {
        let _ = self.block_on(Deadline::after(OPEN), async |session| {
            session
                .disconnect(Disconnect::ByApplication, "", "en")
                .await?;
            // The runtime sends the message only while it runs.
            while !session.is_closed() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Ok(())
        });
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let Some((runtime, session)) = self.parts.take() else {
            return;
        };
        if self.process == std::process::id() {
            // A plain drop of a runtime panics in an async function.
            runtime.shutdown_background();
        } else {
            // After a fork, the parent still uses this connection.
            std::mem::forget((runtime, session));
        }
    }
}

#[derive(Default)]
struct Slot {
    open: Option<Open>,
    /// The number of exchanges that possibly changed the device.
    changes: u64,
    /// The process that has a thread to close the idle connection.
    closer: Option<u32>,
}

/// The place for one connection between two exchanges. Clones share it.
#[derive(Clone, Default)]
pub(super) struct Kept(Arc<Mutex<Slot>>);

fn lock(slot: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Kept {
    /// The number of changes so far, for [`Self::put`].
    pub(super) fn changes(&self) -> u64 {
        lock(&self.0).changes
    }

    /// The connection, with a new channel, if it is still good.
    pub(super) fn take(&self, call: &Call) -> Option<(Open, Channel<Msg>)> {
        let open = lock(&self.0).open.take()?;
        let good = open.process == std::process::id()
            && open.login.elapsed() < AGE
            && open.used.elapsed() < IDLE;
        if !good {
            return None;
        }
        let channel = open.channel(Deadline::after(limit(call).min(OPEN))).ok()?;
        Some((open, channel))
    }

    /// A change begins: no connection from before it reads after it.
    pub(super) fn change(&self) {
        let mut slot = lock(&self.0);
        slot.changes += 1;
        let old = slot.open.take();
        drop(slot);
        drop(old);
    }

    /// Keeps the connection of a read, unless a change began since `changes`.
    pub(super) fn put(&self, mut open: Open, changes: u64) {
        open.used = Instant::now();
        let mut slot = lock(&self.0);
        if slot.changes != changes || slot.open.is_some() {
            return;
        }
        let process = Some(std::process::id());
        if slot.closer != process {
            let place = Arc::downgrade(&self.0);
            let thread = std::thread::Builder::new().name("bigip-ssh-idle".into());
            if thread.spawn(move || close_idle(&place)).is_err() {
                return;
            }
            slot.closer = process;
        }
        slot.open = Some(open);
    }
}

/// Closes the connection when it is idle, and then ends.
#[expect(
    clippy::disallowed_methods,
    reason = "this is the body of a thread, and a browser has none"
)]
fn close_idle(place: &Weak<Mutex<Slot>>) {
    let mut wait = IDLE;
    loop {
        std::thread::sleep(wait);
        let Some(place) = place.upgrade() else {
            return;
        };
        let mut slot = lock(&place);
        if let Some(open) = &slot.open {
            wait = IDLE.saturating_sub(open.used.elapsed());
            if !wait.is_zero() {
                continue;
            }
        }
        slot.closer = None;
        let open = slot.open.take();
        drop(slot);
        if let Some(open) = open {
            open.close();
        }
        return;
    }
}
