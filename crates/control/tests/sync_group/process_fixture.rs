// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The synthetic device lives in the test parent. Each coordinator runs in
//! a child process with its own journal, as in `execution/tests/new_process.rs`.

use super::*;
use bigip_call::clock::{Instant, sleep};
use bigip_execution::{FileStore, Store};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const MODE: &str = "BIGIP_TEST_GROUP_REVERT_PROCESS";
const ADDRESS: &str = "BIGIP_TEST_GROUP_REVERT_DEVICE";
const JOURNAL: &str = "BIGIP_TEST_GROUP_REVERT_JOURNAL";
const BARRIER: &str = "BIGIP_TEST_GROUP_REVERT_BARRIER";
const TEST: &str = "sync_group::process_fixture::grouped_revert_recovers_across_processes";
const LIMIT: Duration = Duration::from_secs(120);

#[derive(Serialize, Deserialize)]
enum Request {
    Rest(String, String, String, Vec<(String, String)>, Vec<u8>),
    Tmsh(String, Option<String>, Option<String>, bool),
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Rest(u16, Vec<(String, String)>, Vec<u8>),
    Tmsh(String, String, Option<i32>),
    Fault(String, String, String, String),
}

impl Reply {
    fn fault(problem: &Problem) -> Self {
        let reply = Self::Fault(
            problem.class.as_str().into(),
            problem.code.clone(),
            problem.message.clone(),
            problem.delivery.as_str().into(),
        );
        // These carriers use only plain transport failures. Fail the
        // fixture if it would otherwise discard information from one.
        assert_eq!(&reply.problem(), problem);
        reply
    }

    fn problem(&self) -> Problem {
        let Self::Fault(class, code, message, delivered) = self else {
            panic!("a fixture reply is not a problem");
        };
        let delivery = match delivered.as_str() {
            "not-sent" => Delivery::NotSent,
            "maybe-delivered" => Delivery::MaybeDelivered,
            "answered" => Delivery::Answered,
            _ => panic!("unknown fixture delivery"),
        };
        Problem::new(Class::parse(class), code, message.clone()).delivered(delivery)
    }
}

struct Remote {
    address: SocketAddr,
    authority: &'static str,
}

impl Remote {
    fn send(&self, request: &Request) -> Reply {
        let mut stream = TcpStream::connect_timeout(&self.address, LIMIT).unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        stream.set_write_timeout(Some(LIMIT)).unwrap();
        writeln!(stream, "{}", serde_json::to_string(request).unwrap()).unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("a reply from the synthetic device")
    }
}

impl HttpExchange for Remote {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        call.check()?;
        match self.send(&Request::Rest(
            self.authority.into(),
            request.method.clone(),
            request.path.clone(),
            request.headers.clone(),
            request.body.clone(),
        )) {
            Reply::Rest(status, headers, body) => Ok(HttpReply {
                status,
                headers,
                body,
            }),
            fault @ Reply::Fault(..) => Err(fault.problem()),
            _ => panic!("expected a REST reply"),
        }
    }
}

impl TmshCarrier for Remote {
    fn protects_replies(&self) -> bool {
        true
    }

    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        call.check()?;
        assert!(!request.secret, "this fixture has no secret inputs");
        match self.send(&Request::Tmsh(
            self.authority.into(),
            request.command.clone(),
            request.input.clone(),
            request.secret,
        )) {
            Reply::Tmsh(stdout, stderr, exit) => Ok(TmshReply {
                stdout,
                stderr,
                exit,
            }),
            fault @ Reply::Fault(..) => Err(fault.problem()),
            _ => panic!("expected a tmsh reply"),
        }
    }
}

fn answer(request: Request, ha: &Arc<Ha>, peer: &Device, dns: &Device) -> Reply {
    let call = Call::new();
    match request {
        Request::Rest(authority, method, path, headers, body) => {
            let request = HttpRequest {
                method,
                path,
                headers,
                body,
            };
            let result = match authority.as_str() {
                "east-a" => WriterExchange(Arc::clone(ha)).exchange(&call, &request),
                "east-b" => peer.exchange(&call, &request),
                "dns" => DnsExchange {
                    ha: Arc::clone(ha),
                    device: dns.clone(),
                }
                .exchange(&call, &request),
                _ => panic!("unknown synthetic authority"),
            };
            match result {
                Ok(reply) => Reply::Rest(reply.status, reply.headers, reply.body),
                Err(problem) => Reply::fault(&problem),
            }
        }
        Request::Tmsh(authority, command, input, secret) => {
            let local = match authority.as_str() {
                "east-a" => A,
                "east-b" => B,
                _ => panic!("unknown synthetic group member"),
            };
            let carrier = Peer {
                ha: Arc::clone(ha),
                local,
            };
            match carrier.run(
                &call,
                &TmshRequest {
                    command,
                    input,
                    secret,
                },
            ) {
                Ok(reply) => Reply::Tmsh(reply.stdout, reply.stderr, reply.exit),
                Err(problem) => Reply::fault(&problem),
            }
        }
    }
}

struct Host {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Host {
    fn start(ha: Arc<Ha>, peer: Device, dns: Device) -> Self {
        // Only the synthetic carriers receive requests; no appliance is used.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            while !stopped.load(SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        sleep(Duration::from_millis(5)).unwrap();
                        continue;
                    }
                    Err(error) => panic!("fixture accept: {error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(LIMIT)).unwrap();
                stream.set_write_timeout(Some(LIMIT)).unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream).read_line(&mut line).unwrap();
                let request = serde_json::from_str(&line).unwrap();
                let reply = answer(request, &ha, &peer, &dns);
                writeln!(stream, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
            }
        });
        Self {
            address,
            stop,
            worker: Some(worker),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Process(Child);

impl Process {
    fn start(mode: &str, host: &Host, journal: &Path, barrier: &Path) -> Self {
        Self(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(MODE, mode)
                .env(ADDRESS, host.address.to_string())
                .env(JOURNAL, journal)
                .env(BARRIER, barrier)
                .spawn()
                .unwrap(),
        )
    }

    fn wait(&mut self, mode: &str) {
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                assert!(status.success(), "{mode}: {status}");
                return;
            }
            assert!(Instant::now() < deadline, "{mode} did not finish");
            sleep(Duration::from_millis(10)).unwrap();
        }
    }

    fn ready(&mut self, path: &Path) {
        let deadline = Instant::now() + LIMIT;
        while !path.exists() {
            assert!(
                self.0.try_wait().unwrap().is_none(),
                "contender exited before prepare"
            );
            assert!(Instant::now() < deadline, "contender did not prepare");
            sleep(Duration::from_millis(10)).unwrap();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn child(mode: &str) -> Result<(), Error> {
    let address: SocketAddr = std::env::var(ADDRESS).unwrap().parse().unwrap();
    assert!(address.ip().is_loopback());
    let journal = PathBuf::from(std::env::var_os(JOURNAL).unwrap());
    let barrier = PathBuf::from(std::env::var_os(BARRIER).unwrap());
    let remote = |authority| Remote { address, authority };
    let drivers = |authority| {
        Driver::from([
            RestDriver::new(Connection::exchange(remote(authority))).into(),
            TmshDriver::new(Connection::tmsh(remote(authority))).into(),
        ])
    };
    let adaptor = blocking::Adaptor::open(
        [
            ("east-a", drivers("east-a")),
            ("east-b", drivers("east-b")),
            (
                "dns",
                Driver::from(RestDriver::new(Connection::exchange(remote("dns")))),
            ),
        ],
        Providers::journal(&journal)?,
    )?;
    let estate = if mode == "contender" {
        // No DNS lock can mask the revision check in the other journal.
        Estate::new(adaptor, vec![])
    } else {
        serving_estate(adaptor)
    };
    let call = Call::new();
    match mode {
        "owner" | "contender" => {
            let (request, policy, value) = if mode == "owner" {
                ("group-revert-process-owner", ReleasePolicy::Revert, 6)
            } else {
                ("group-revert-process-contender", ReleasePolicy::Retry, 22)
            };
            let mut tx = estate.transaction(request, &stage());
            tx.policy(policy)
                .sync_group("east-a", audit(), Some(FLOATING.into()), true)?;
            set_ratio(&mut tx, value)?;
            let prepared = tx.prepare(&call)?;
            // The parent arms the commit fault only after the owner has
            // prepared. The contender waits until the owner's reverse push.
            std::fs::write(barrier.join(format!("{mode}-ready")), []).unwrap();
            let ready_to_commit = barrier.join(format!("{mode}-go"));
            let deadline = Instant::now() + LIMIT;
            while !ready_to_commit.exists() {
                assert!(Instant::now() < deadline, "{mode} was not released");
                sleep(Duration::from_millis(10)).unwrap();
            }
            if mode == "owner" {
                assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
            } else {
                let error = prepared.commit(&call).unwrap_err();
                assert_eq!(error.problem().code, "bigip.preview.changed");
                assert_eq!(estate.recover(&call)?, []);
            }
        }
        "recover-pending" => {
            assert_eq!(estate.recover(&call)?[0].state, EstateState::Decided);
        }
        "recover-settled" => {
            assert_eq!(estate.recover(&call)?[0].state, EstateState::Partial);
            assert_eq!(estate.recover(&call)?, []);
        }
        _ => panic!("unknown fixture mode"),
    }
    Ok(())
}

#[test]
#[cfg_attr(
    not(fixture_deferred_inverse),
    ignore = "needs the deferred group inverse"
)]
fn grouped_revert_recovers_across_processes() -> Result<(), Error> {
    if let Ok(mode) = std::env::var(MODE) {
        return child(&mode);
    }
    let directory = Directory(std::env::temp_dir().join(format!(
        "bigip-grouped-revert-process-{}",
        std::process::id()
    )));
    std::fs::create_dir_all(&directory.0).unwrap();
    let owner = directory.0.join("owner");
    let other = directory.0.join("contender");
    let (ha, peer, dns) = lab_devices();
    ha.forward_ack.store(true, SeqCst);
    let mut host = Host::start(Arc::clone(&ha), peer.clone(), dns.clone());

    let mut contender = Process::start("contender", &host, &other, &directory.0);
    contender.ready(&directory.0.join("contender-ready"));
    assert_eq!(ratio(&ha.writer), 2);
    assert_eq!(locks(&ha.writer), 0);

    // Both coordinators are distinct processes. The owner exits with the
    // reverse push unresolved, leaving its journal for a new process.
    let mut coordinator = Process::start("owner", &host, &owner, &directory.0);
    assert_ne!(coordinator.0.id(), contender.0.id());
    coordinator.ready(&directory.0.join("owner-ready"));
    dns.fault("PATCH", "/mgmt/tm/transaction/", false);
    std::fs::write(directory.0.join("owner-go"), []).unwrap();
    coordinator.wait("owner");
    let store = FileStore::open(&owner)?;
    let other_store = FileStore::open(&other)?;
    let records = store.estates()?;
    let contenders = other_store.estates()?;
    assert_eq!((records.len(), contenders.len()), (1, 1));
    let id = &records[0].id;
    let contender_id = &contenders[0].id;
    assert_grouped_revert_pending(&store, id)?;
    assert_revert_dispatches(&ha, &peer, &dns);
    assert_separate_journals(&store, id, &other_store, contender_id)?;

    let before = traffic_log_lengths(&ha, &peer, &dns);
    std::fs::write(directory.0.join("contender-go"), []).unwrap();
    contender.wait("contender");
    assert_traffic_reads_only(&ha, &peer, &dns, before);
    assert_revert_dispatches(&ha, &peer, &dns);

    Process::start("recover-pending", &host, &owner, &directory.0).wait("recover-pending");
    ha.active_b.store(true, SeqCst);
    ha.reverse_converged.store(true, SeqCst);
    Process::start("recover-settled", &host, &owner, &directory.0).wait("recover-settled");
    assert_grouped_revert_settled(&store, id)?;
    assert_revert_dispatches(&ha, &peer, &dns);
    host.stop();
    Ok(())
}
