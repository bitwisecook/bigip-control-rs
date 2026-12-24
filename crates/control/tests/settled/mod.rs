// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Settles the run of an engine change in a journal, without a capability.

use std::sync::Arc;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Receipt, Recorder, Transactions};
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_control::blocking::Transaction;
use bigip_control::{Call, Problem};
use bigip_execution::{AttemptRecord, Executor, FileStore, RunRecord, Store};
use bigip_transport::HttpExchange;

struct Journal<'a>(&'a FileStore, &'a str);

impl Recorder for Journal<'_> {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        let mut record = self.0.get(self.1)?.unwrap();
        record.attempts[0].receipt = Some(receipt.to_json());
        self.0.put(&record)
    }
}

/// Sends the only unit of a transaction with the codec, then settles its run as
/// a restarted program does.
pub fn settle<E: HttpExchange + 'static>(
    store: &FileStore,
    codec: RestCodec<E>,
    transaction: &Transaction,
    owner: &str,
    request: &str,
) -> RunRecord {
    let call = Call::new();
    let codec = Arc::new(codec);
    let writes = Writes {
        source: codec.clone(),
        transactions: codec.clone(),
    };
    let appliance = Appliance::new("edge", Bound::Codec(codec.clone()), Some(writes));
    let executor = Executor::new(store, &appliance).for_owner(Some(owner));
    let preview = transaction.preview();
    let edits: Vec<_> = transaction.edits().cloned().collect();
    let run = executor.admit(request, &preview, &edits).unwrap();
    let unit = &preview.units_for_execution()[0];
    let mut record = store.get(&run.0).unwrap().unwrap();
    let attempt = format!("{}.1", run.0);
    record.attempts.push(AttemptRecord {
        id: attempt.clone(),
        unit: unit.to_json(),
        receipt: None,
        revoked: false,
        index: 0,
    });
    store.put(&record).unwrap();
    codec.submit(&call, unit, &run.0, &attempt, &Journal(store, &run.0));
    executor.drive(&call, &run).unwrap()
}
