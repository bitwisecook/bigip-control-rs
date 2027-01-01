# Rust management examples

[Rust manual](index.md)

## Transport

A REST session combines an HTTPS exchange and its credentials. The connection
example opens that session, reads device roles and closes it.

[Transport guide](../../../docs/guides/transport.md) · [Rust session example](index.md#check-the-roles-of-an-account)

## iControl REST protocol

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Bind the pool's canonical
path and use the native REST inspector to read its status, headers and body.

```sh
cargo run --locked -p bigip-control --example inspect_rest -- GET '/mgmt/tm/ltm/pool/{resource-id}' /Common/web
```

[REST protocol guide](../../../docs/guides/rest-protocol.md) · [Rust inspector](../examples/inspect_rest.rs)

## Checked object lifecycle

[Checked object lifecycle](../../../docs/guides/object-lifecycle.md)

A checked change depends on an earlier observation. This program gets its
operation, the inverse and the fence. It does not connect to a device.

```rust
use serde_json::json;
use bigip_control::{ObjectId, estate::{CooperativeFence, lifecycle::{Change, CheckedChange, Observation}}};

fn main() {
    // The iRule is not on the device, and we have the revision of that fact.
    let object = ObjectId::new("east", "ltm/rule", "/Common/App/example");
    let expected = Observation::VersionedAbsent {
        revision: "fixture-absence-1".into(),
    };
    let desired = json!({"source": "when HTTP_REQUEST { }"});
    // Ask for a change that is correct only if the iRule is still not there.
    let edit = CheckedChange {
        object: &object,
        expected: &expected,
        owner: "checkout",
        change: Change::Ensure(&desired),
    };
    // The library knows the writes of this change, and the lock that it needs.
    assert!(edit.operations().is_some());
    assert!(CooperativeFence::for_change(edit).is_ok());
}
```
