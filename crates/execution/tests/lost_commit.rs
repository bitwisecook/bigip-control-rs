// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The commit of a REST transaction that is sent and that the device never
//! receives. A recovery settles it from the state of the transaction and the
//! fence, and no recovery sends a second commit.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::{Appliance, Bound, Preview, Writes};
use bigip_call::{Call, Delivery, Problem, RunRef};
use bigip_execution::{Executor, LATE_COMMIT, MemoryStore, RunRecord, RunState, Store, problem_of};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_fixture::{Device, Generations, Point};
use serde_json::{Value as Json, json};

const TRANSACTION: &str = "/mgmt/tm/transaction/";
const POOL: &str = "/P/new";
const POLICY: &str = "/P/lp";
const DRAFT: &str = "/P/Drafts/lp";

fn empty_pool_fixture(call: &Call) -> (Device, Appliance, [Edit; 1], Preview) {
    let device = Device::with_pool("/P/shared", &[]);
    let codec = Arc::new(RestCodec::new(device.clone()));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let key = pool(POOL);
    let view = appliance.load(call, std::slice::from_ref(&key)).unwrap();
    let edits = [Edit::Add {
        key,
        fields: std::collections::BTreeMap::new(),
    }];
    let draft = appliance.preview(&view, &edits);
    let mut approved = appliance.qualify(call, &draft, &edits).unwrap();
    approved.typed_intent = Some(bigip_execution::intent_digest(None, &edits, None));
    (device, appliance, edits, approved)
}

#[test]
fn an_exact_fence_review_is_stale_after_the_fence_epoch_moves() {
    let call = Call::new();
    let (device, appliance, edits, approved) = empty_pool_fixture(&call);
    let name = &approved.units_for_execution()[0].fence;
    assert!(name.starts_with("bigip_fence_"));
    let store = MemoryStore::default();
    let run = Executor::new(&store, &appliance)
        .with_exact_fences(true)
        .admit("reviewed-pool", &approved, &edits)
        .unwrap();

    device.state().data_groups.insert(
        format!("/P/{name}"),
        ([("other.1".into(), "other".into())].into(), 1),
    );
    let record = Executor::new(&store, &appliance)
        .drive(&call, &run)
        .unwrap();
    assert!(record.exact_fences);
    assert_eq!(record.state, RunState::NotCommitted);
    assert_eq!(record.cause.unwrap().0, "bigip.preview.changed");
    assert_eq!(record.attempts, []);
    assert!(!device.state().pools.contains_key(POOL));
    assert!(!device.state().log.iter().any(|(method, _)| method != "GET"));
}

#[test]
fn sealing_a_missing_native_attempt_fences_a_late_admission() {
    let call = Call::new();
    let (device, appliance, edits, approved) = empty_pool_fixture(&call);
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance).with_exact_fences(true);
    let sealed = executor
        .seal_missing_native("writer-lost-before-admission", &approved, &edits)
        .unwrap();
    let late = executor
        .admit("writer-lost-before-admission", &approved, &edits)
        .unwrap();
    assert_eq!(late, sealed);
    let status = executor.drive(&call, &late).unwrap();
    assert_eq!(status.state, RunState::NotCommitted);
    assert_eq!(status.proof.as_deref(), Some("not-sent"));
    assert_eq!(status.attempts, []);
    assert!(status.released);

    let admitted = executor
        .admit("writer-admitted-first", &approved, &edits)
        .unwrap();
    let raced = executor
        .seal_missing_native("writer-admitted-first", &approved, &edits)
        .unwrap();
    assert_eq!(raced, admitted);
    assert_eq!(executor.status(&raced).unwrap().state, RunState::Admitted);
    assert!(!device.state().log.iter().any(|(method, _)| method != "GET"));
}

#[test]
fn inspecting_an_admitted_native_run_releases_only_its_unused_creation_claim() {
    use bigip_adaptor::CreationClaims;
    use bigip_adaptor::port::key_json;
    use bigip_execution::{Claim, Creation, FileStore, claim_id};

    let call = Call::new();
    let (device, appliance, edits, mut approved) = empty_pool_fixture(&call);
    let directory =
        std::env::temp_dir().join(format!("bigip-unused-native-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let store = FileStore::open(&directory).unwrap();
    let writer = Executor::new(&store, &appliance)
        .for_owner(Some("checkout"))
        .with_exact_fences(true);
    let policy = CreationClaims::Create;
    approved.typed_intent = Some(bigip_execution::intent_digest(
        Some("checkout"),
        &edits,
        Some(&policy),
    ));
    approved.creation_claims = Some(policy);
    let run = writer
        .admit("admitted-before-crash", &approved, &edits)
        .unwrap();
    let reserved = Claim {
        authority: "east-a".into(),
        key: key_json(&pool(POOL)),
        owner: "checkout".into(),
        managed: vec![],
        revision: None,
        digest: String::new(),
        actor: "checkout".into(),
        approval: approved.digest(),
        at: 1,
        creation: Some(Creation {
            run: run.0.clone(),
            pending: true,
        }),
    };
    store.put_claim(&reserved, None).unwrap();
    let unrelated = Claim {
        key: key_json(&pool("/P/shared")),
        creation: None,
        ..reserved.clone()
    };
    store.put_claim(&unrelated, None).unwrap();

    let recovered = FileStore::open(&directory).unwrap();
    let record = Executor::new(&recovered, &appliance)
        .inspect_attempt(&call, &run)
        .unwrap();
    assert_eq!(record.state, RunState::NotCommitted);
    assert_eq!(record.attempts, []);
    assert_eq!(writer.drive(&call, &run).unwrap(), record);
    assert_eq!(
        store.get_claim(&claim_id("east-a", &pool(POOL))).unwrap(),
        None
    );
    assert_eq!(
        store
            .get_claim(&claim_id("east-a", &pool("/P/shared")))
            .unwrap(),
        Some(unrelated)
    );
    assert!(!device.state().log.iter().any(|(method, _)| method != "GET"));
    std::fs::remove_dir_all(directory).unwrap();
}

/// What the device says about the transaction during a recovery.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    /// What the fixture has.
    Truth,
    /// This state.
    State(&'static str),
    /// The service starts, and does not have its paths yet.
    Starting,
    /// The service starts, and has every path except the one of the fence.
    FenceStarting,
    /// Another account made the transaction.
    Refused,
    /// The queue of another run.
    OtherQueue,
    /// The commit arrives just before the delete.
    CommitsFirst,
}

/// A device that never receives one commit.
struct Cut {
    device: Device,
    lost: usize,
    commits: AtomicUsize,
    says: Mutex<Says>,
}

impl HttpExchange for Cut {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let on_transaction = request.path.starts_with(TRANSACTION);
        let method = request.method.as_str();
        if on_transaction && method == "PATCH" {
            if self.commits.fetch_add(1, Ordering::SeqCst) + 1 == self.lost {
                self.device
                    .fault_at("PATCH", &request.path, Point::AfterSend);
            }
            return self.device.exchange(call, request);
        }
        let says = *self.says.lock().unwrap();
        if on_transaction && method == "DELETE" && says == Says::CommitsFirst {
            self.device
                .exchange(call, &HttpRequest::new("PATCH", &request.path))?;
        }
        let starting = match says {
            Says::Starting => true,
            Says::FenceStarting => request.path.contains("/ltm/data-group/"),
            _ => false,
        };
        if on_transaction && says == Says::Refused {
            return Ok(HttpReply {
                status: 403,
                headers: vec![],
                body: json!({"code": 403, "message": "Forbidden"})
                    .to_string()
                    .into_bytes(),
            });
        }
        if starting && method == "GET" {
            let path = request.path.trim_start_matches("/mgmt");
            let text = format!("URI path {path} not registered.  Please verify URI is supported");
            return Ok(HttpReply {
                status: 404,
                headers: vec![],
                body: json!({"code": 404, "message": text})
                    .to_string()
                    .into_bytes(),
            });
        }
        let mut reply = self.device.exchange(call, request)?;
        if on_transaction && method == "GET" {
            let mut body: Json = serde_json::from_slice(&reply.body).unwrap();
            match says {
                Says::State(state) => body["state"] = json!(state),
                Says::OtherQueue if request.path.ends_with("/commands") => {
                    body["items"][0]["body"]["records"][0]["name"] = json!("other.1");
                }
                _ => {}
            }
            reply.body = body.to_string().into_bytes();
        }
        Ok(reply)
    }
}

/// A run whose last commit is lost: the create of a pool, or the publish of a
/// policy after the commit of its draft.
struct Lost {
    cut: Arc<Cut>,
    appliance: Appliance,
    store: MemoryStore,
    run: RunRef,
    policy: bool,
}

struct Shared(Arc<Cut>);

impl HttpExchange for Shared {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.0.exchange(call, request)
    }
}

impl Lost {
    fn new(policy: bool) -> Self {
        let device = Device::with_pool("/P/a", &[]);
        device.add_ltm_policy(POLICY, &[]);
        let cut = Arc::new(Cut {
            device,
            lost: if policy { 2 } else { 1 },
            commits: AtomicUsize::new(0),
            says: Mutex::new(Says::Truth),
        });
        let codec = Arc::new(RestCodec::new(Shared(cut.clone())));
        let writes = Writes {
            transactions: codec.clone(),
            source: codec.clone(),
        };
        let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
        let edit = if policy {
            Edit::Set {
                key: ObjectRef::new("ltm/policy", POLICY),
                path: FieldPath::new(["strategy"]),
                value: Value::Text("/Common/all-match".into()),
            }
        } else {
            Edit::Add {
                key: pool(POOL),
                fields: std::collections::BTreeMap::new(),
            }
        };
        let key = if policy {
            ObjectRef::new("ltm/policy", POLICY)
        } else {
            pool(POOL)
        };
        let call = Call::new();
        let view = appliance.load(&call, &[key]).unwrap();
        let preview = appliance.preview(&view, std::slice::from_ref(&edit));
        assert_eq!(
            preview.units_for_execution().len(),
            if policy { 2 } else { 1 }
        );
        let store = MemoryStore::default();
        let executor = Executor::new(&store, &appliance);
        let run = executor.admit("req-1", &preview, &[edit]).unwrap();
        let record = executor.drive(&call, &run).unwrap();
        assert_eq!(record.state, RunState::InDoubt, "{record:#?}");
        let lost = Self {
            cut,
            appliance,
            store,
            run,
            policy,
        };
        assert!(!lost.changed());
        assert_eq!(lost.drafted(), policy);
        lost
    }

    fn recover(&self) -> RunRecord {
        let executor = Executor::new(&self.store, &self.appliance);
        executor.recover(&Call::new(), LATE_COMMIT).unwrap();
        assert_eq!(
            self.cut.commits.load(Ordering::SeqCst),
            self.cut.lost,
            "no second commit"
        );
        executor.status(&self.run).unwrap()
    }

    fn says(&self, says: Says) {
        *self.cut.says.lock().unwrap() = says;
    }

    fn drafted(&self) -> bool {
        self.cut.device.state().ltm_policies.contains_key(DRAFT)
    }

    fn changed(&self) -> bool {
        let state = self.cut.device.state();
        if self.policy {
            state.ltm_policies[POLICY]["strategy"] == "/Common/all-match"
        } else {
            state.pools.contains_key(POOL)
        }
    }

    /// The path of the transaction whose commit is lost.
    fn transaction(&self) -> String {
        let state = self.cut.device.state();
        let commit = state.log.iter().rfind(|(method, _)| method == "PATCH");
        commit.unwrap().1.clone()
    }

    fn deletes(&self) -> usize {
        let path = self.transaction();
        let state = self.cut.device.state();
        let deletes = state
            .log
            .iter()
            .filter(|(method, line)| method == "DELETE" && *line == path);
        deletes.count()
    }

    /// The device removes the transaction, as at its idle limit.
    fn expire(&self) {
        let request = HttpRequest::new("DELETE", self.transaction());
        self.cut.device.exchange(&Call::new(), &request).unwrap();
    }

    /// Changes the time of the commit in the journal.
    fn sent_at(&self, change: impl Fn(u64) -> Option<u64>) {
        let mut record = self.store.get(&self.run.0).unwrap().unwrap();
        let receipt = record.attempts.last_mut().unwrap().receipt.as_mut();
        let at = &mut receipt.unwrap()["rest"]["at"];
        *at = json!(change(at.as_u64().unwrap()));
        self.store.put(&record).unwrap();
    }

    fn settled_as_not_committed(&self, record: &RunRecord) {
        assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
        assert_eq!(record.proof.as_deref(), Some("revoked"));
        let problem = problem_of(record).unwrap();
        assert_eq!(&*problem.code, "bigip.commit.lost");
        assert_eq!(problem.delivery, Delivery::NotSent);
        assert!(!self.changed() && !self.drafted());
        assert_eq!(self.recover().state, RunState::NotCommitted);
    }
}

fn both(check: impl Fn(Lost)) {
    for policy in [false, true] {
        check(Lost::new(policy));
    }
}

#[test]
fn an_open_transaction_is_deleted_and_the_run_did_not_commit() {
    both(|lost| {
        let record = lost.recover();
        lost.settled_as_not_committed(&record);
        assert_eq!(lost.deletes(), 1);
        // The commit arrives after all, and finds nothing.
        let late = HttpRequest::new("PATCH", lost.transaction());
        let reply = lost.cut.device.exchange(&Call::new(), &late).unwrap();
        assert_eq!(reply.status, 404);
        assert!(!lost.changed());
    });
}

#[test]
fn a_commit_that_arrives_before_the_recovery_is_found() {
    both(|lost| {
        let late = HttpRequest::new("PATCH", lost.transaction());
        lost.cut.device.exchange(&Call::new(), &late).unwrap();
        assert_eq!(lost.recover().state, RunState::Committed);
        assert!(lost.changed() && !lost.drafted());
        assert_eq!(lost.deletes(), 0);
    });
}

#[test]
fn a_commit_that_ends_just_before_the_delete_is_found_by_its_fence() {
    both(|lost| {
        lost.says(Says::CommitsFirst);
        assert_eq!(lost.recover().state, RunState::Committed);
        assert!(lost.changed());
    });
}

#[test]
fn a_transaction_that_runs_stays_in_doubt_until_it_ends() {
    for state in ["VALIDATING", "COMMITTING", "A-NEW-STATE"] {
        both(|lost| {
            lost.says(Says::State(state));
            assert_eq!(lost.recover().state, RunState::InDoubt, "{state}");
            assert_eq!(lost.deletes(), 0, "{state}");
            lost.says(Says::Truth);
            let record = lost.recover();
            lost.settled_as_not_committed(&record);
        });
    }
}

#[test]
fn a_transaction_that_is_gone_settles_after_its_longest_life() {
    both(|lost| {
        lost.expire();
        assert_eq!(lost.recover().state, RunState::InDoubt);
        lost.sent_at(|at| Some(at - 400));
        assert_eq!(lost.recover().state, RunState::InDoubt);
        lost.sent_at(|at| Some(at - 20));
        let record = lost.recover();
        lost.settled_as_not_committed(&record);
    });
}

/// A restore of the device takes the change and its fence back.
#[test]
fn a_commit_that_a_restore_took_back_is_not_sent_again() {
    both(|lost| {
        let archive = lost.cut.device.archive();
        let late = HttpRequest::new("PATCH", lost.transaction());
        lost.cut.device.exchange(&Call::new(), &late).unwrap();
        assert!(lost.changed());
        lost.cut.device.restore(&archive, Generations::Archived);
        assert_eq!(lost.recover().state, RunState::InDoubt);
        lost.sent_at(|at| Some(at - 420));
        let record = lost.recover();
        lost.settled_as_not_committed(&record);
    });
}

#[test]
fn a_service_that_starts_proves_nothing_about_the_commit() {
    for says in [Says::Starting, Says::FenceStarting] {
        both(|lost| {
            // The commit took effect, and its transaction is gone.
            let late = HttpRequest::new("PATCH", lost.transaction());
            lost.cut.device.exchange(&Call::new(), &late).unwrap();
            lost.expire();
            lost.sent_at(|at| Some(at - 420));
            lost.says(says);
            assert_eq!(lost.recover().state, RunState::InDoubt, "{says:?}");
            lost.says(Says::Truth);
            assert_eq!(lost.recover().state, RunState::Committed, "{says:?}");
        });
    }
}

#[test]
fn a_refused_read_of_the_transaction_keeps_the_doubt() {
    both(|lost| {
        lost.sent_at(|at| Some(at - 420));
        lost.says(Says::Refused);
        assert_eq!(lost.recover().state, RunState::InDoubt);
        assert_eq!(lost.deletes(), 0);
        lost.says(Says::Truth);
        let record = lost.recover();
        lost.settled_as_not_committed(&record);
    });
}

#[test]
fn a_journal_without_the_time_of_the_commit_keeps_the_doubt() {
    both(|lost| {
        lost.sent_at(|_| None);
        lost.expire();
        assert_eq!(lost.recover().state, RunState::InDoubt);
        assert_eq!(lost.drafted(), lost.policy);
    });
}

#[test]
fn a_transaction_of_another_run_is_never_deleted() {
    both(|lost| {
        lost.says(Says::OtherQueue);
        assert_eq!(lost.recover().state, RunState::InDoubt);
        assert_eq!(lost.deletes(), 0);
    });
}

/// The recovery can come long after the run, so another writer can own the draft.
#[test]
fn a_settled_publish_leaves_a_draft_that_another_writer_changed() {
    let lost = Lost::new(true);
    lost.cut.device.state().ltm_policies.get_mut(DRAFT).unwrap()["strategy"] =
        json!("/Common/best-match");
    let record = lost.recover();
    assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
    assert!(lost.drafted() && !lost.changed());
    let problem = problem_of(&record).unwrap();
    assert!(problem.message.contains("no longer shows"), "{problem}");
    assert_eq!(lost.recover().draft_left, record.draft_left);
    assert!(lost.drafted());
}

/// The cleanup after a settled publish fails, and the next recovery ends it.
#[test]
fn a_draft_that_stays_after_a_settled_publish_goes_later() {
    let lost = Lost::new(true);
    for _ in 0..4 {
        let point = Point::BeforeSend;
        let draft = "/mgmt/tm/ltm/policy/~P~Drafts~lp";
        lost.cut.device.fault_at("DELETE", draft, point);
    }
    let record = lost.recover();
    lost.cut.device.clear_faults();
    assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
    assert!(lost.drafted());
    let record = lost.recover();
    lost.settled_as_not_committed(&record);
}
