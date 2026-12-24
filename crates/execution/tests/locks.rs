// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The lock pair through each codec, as the lab table of layers.md "Locks"
//! gives it: each change by a token that is gone fails as a whole.

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::lock::{held_group, lock_group};
use bigip_adaptor::port::Transactions;
use bigip_call::{Call, Class};
use bigip_object::ObjectRef;
use bigip_transport_fixture::Device;

fn key() -> ObjectRef {
    ObjectRef::new("ltm/virtual", "/P/vs")
}

fn groups(device: &Device) -> Vec<String> {
    device.state().data_groups.keys().cloned().collect()
}

fn each_rule(codec: &dyn Transactions, device: &Device) {
    let call = Call::new();
    let key = key();
    let lock = format!("/P/{}", lock_group(&key));
    let held = |token: &str| format!("/P/{}", held_group(&key, token));

    codec
        .lock(&call, bigip_adaptor::lock::LockOp::Acquire, &key, "a1", 100)
        .unwrap();
    assert_eq!(groups(device), [held("a1"), lock.clone()]);
    assert!(codec.holds(&call, &key, "a1").unwrap());
    let holder = codec.holder(&call, &key).unwrap().unwrap();
    assert_eq!((holder.token.as_str(), holder.expiry), ("a1", 100));

    let taken = codec
        .lock(&call, bigip_adaptor::lock::LockOp::Acquire, &key, "a2", 100)
        .unwrap_err();
    assert_eq!(
        (taken.class, taken.code.as_str()),
        (Class::Conflict, "bigip.lock.held")
    );
    assert_eq!(groups(device), [held("a1"), lock.clone()]);

    codec.renew(&call, &key, "a1", 200).unwrap();
    assert_eq!(device.state().data_groups[&lock].0["expiry"], "200");
    assert_eq!(
        codec.renew(&call, &key, "a2", 300).unwrap_err().code,
        "bigip.lock.lost"
    );

    codec.steal(&call, &key, "a1", "a2", 400).unwrap();
    assert_eq!(groups(device), [held("a2"), lock.clone()]);
    assert!(!codec.holds(&call, &key, "a1").unwrap());
    // Only one stealer: the old token is gone.
    assert_eq!(
        codec.steal(&call, &key, "a1", "a3", 500).unwrap_err().code,
        "bigip.lock.lost"
    );
    assert_eq!(
        codec.unlock(&call, &key, "a1").unwrap_err().code,
        "bigip.lock.lost"
    );
    assert_eq!(groups(device), [held("a2"), lock.clone()]);

    codec.unlock(&call, &key, "a2").unwrap();
    assert_eq!(codec.holder(&call, &key).unwrap(), None);
    assert_eq!(groups(device), Vec::<String>::new());
}

#[test]
fn rest_locks_follow_the_lab_table() {
    let device = Device::default();
    each_rule(&RestCodec::new(device.clone()), &device);
}

#[test]
fn tmsh_locks_follow_the_lab_table() {
    let device = Device::default();
    each_rule(&TmshCodec::new(device.clone()), &device);
}

#[test]
fn a_switch_releases_its_locks_before_the_fence() {
    let key = key();
    let held = [(key.clone(), "a1".to_owned())];
    let rest = RestCodec::new(Device::default())
        .release_steps(&held)
        .unwrap();
    let tmsh = TmshCodec::new(Device::default())
        .release_steps(&held)
        .unwrap();
    let natives = |steps: &[bigip_adaptor::port::Step]| {
        steps
            .iter()
            .map(bigip_adaptor::port::Step::native)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        natives(&rest),
        [
            format!(
                "DELETE /mgmt/tm/ltm/data-group/internal/~P~{}",
                held_group(&key, "a1")
            ),
            format!(
                "DELETE /mgmt/tm/ltm/data-group/internal/~P~{}",
                lock_group(&key)
            ),
        ]
    );
    assert_eq!(
        natives(&tmsh),
        [
            format!(
                "delete ltm data-group internal /P/{}",
                held_group(&key, "a1")
            ),
            format!("delete ltm data-group internal /P/{}", lock_group(&key)),
        ]
    );
}
