// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Source URLs: the agent serves the content of one operation at a URL with
//! a token for one use, and the device gets the content from it. The device
//! must be able to reach the URL from its management address.

use std::fmt;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use bigip_call::clock::Instant;
use bigip_call::{Advice, Class, Problem};

use super::{Digest, FileError, FileName};

/// One use of a source URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Served {
    /// The address that got the content.
    pub peer: SocketAddr,
    /// The bytes sent.
    pub bytes: u64,
}

/// A URL that serves one content one time, until its life ends.
pub struct SourceUrl {
    url: String,
    done: Receiver<Served>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for SourceUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The URL holds the token.
        f.debug_struct("SourceUrl").finish_non_exhaustive()
    }
}

fn token() -> Result<String, FileError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| {
        Problem::new(
            Class::Unavailable,
            "bigip.file.token",
            "the system gave no random bytes for a token",
        )
    })?;
    Ok(hex::encode(bytes))
}

/// The path of a `GET` request, such as `/a/b` in `GET /a/b HTTP/1.1`, once
/// its head is complete.
fn requested(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while head.len() < 8192 {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&head) {
            Ok(httparse::Status::Complete(_)) => {
                return (request.method? == "GET").then(|| request.path.map(str::to_owned))?;
            }
            Ok(httparse::Status::Partial) => {}
            Err(_) => return None,
        }
    }
    None
}

impl SourceUrl {
    /// Serves the content at a new URL, on a listener bound to `listen`, with
    /// `host` as the host name of the URL. The URL works one time, for
    /// `life`.
    ///
    /// # Errors
    /// `invalid`, code `bigip.file.source`, when the content does not have
    /// the digest; `unavailable` when the listener cannot bind.
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the body of a thread, and a browser has none"
    )]
    pub fn serve(
        listen: SocketAddr,
        host: &str,
        name: &FileName,
        content: Arc<[u8]>,
        digest: &Digest,
        life: Duration,
    ) -> Result<Self, FileError> {
        if &Digest::of(&content) != digest {
            let mut problem = Problem::new(
                Class::Invalid,
                "bigip.file.source",
                "the content does not have the digest that it gives",
            );
            problem.retry = Advice::Never;
            return Err(problem);
        }
        let listener = TcpListener::bind(listen)
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .map_err(|e| {
                Problem::new(
                    Class::Unavailable,
                    "bigip.file.listen",
                    format!("cannot serve a source URL on {listen}: {e}"),
                )
            })?;
        let port = listener.local_addr().map_or(listen.port(), |a| a.port());
        let path = format!("/{}/{}", token()?, name.as_str());
        let url = format!("http://{host}:{port}{path}");
        let (sender, done) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let end = Instant::now() + life;
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) && Instant::now() < end {
                let Ok((mut stream, peer)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                if requested(&mut stream).as_deref() == Some(path.as_str()) {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        content.len()
                    );
                    let sent = stream
                        .write_all(head.as_bytes())
                        .and_then(|()| stream.write_all(&content))
                        .and_then(|()| stream.flush());
                    if sent.is_ok() {
                        let _ = sender.send(Served {
                            peer,
                            bytes: content.len() as u64,
                        });
                        return;
                    }
                } else {
                    // Another path does not spend the use.
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            }
        });
        Ok(Self {
            url,
            done,
            stop,
            thread: Some(thread),
        })
    }

    /// The URL, with its token. Give it only to the device.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Waits until the device got the content.
    ///
    /// # Errors
    /// `deadline`, code `bigip.file.not-fetched`, when no one got it in the
    /// time.
    pub fn wait(&self, limit: Duration) -> Result<Served, FileError> {
        self.done.recv_timeout(limit).map_err(|error| {
            let message = match error {
                RecvTimeoutError::Timeout => "the device did not get the source URL in the time",
                RecvTimeoutError::Disconnected => "the source URL ended before the device got it",
            };
            Problem::new(Class::Deadline, "bigip.file.not-fetched", message)
        })
    }
}

impl Drop for SourceUrl {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
