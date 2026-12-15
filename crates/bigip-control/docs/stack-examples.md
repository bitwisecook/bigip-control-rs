# Rust management examples

[Rust manual](index.md)

## Transport

[Transport](../../../docs/guides/transport.md)

Set `BIGIP_HOST` to the management host and `BIGIP_TOKEN` to a valid
authentication token. Run each program as a Cargo example with access to
the `bigip-control` crate.

```rust
use std::env;
use bigip_control::{
    api::Api,
    transport::{Authentication, Client, Options},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let host = env::var("BIGIP_HOST")?;
    let token = env::var("BIGIP_TOKEN")?;
    let api = Api::new(Client::new(&host, Authentication::Token(&token), &Options::default())?);
    let appliance = bigip_control::appliance::Appliance::connect(api)?;
    println!("{:?}", appliance.identity());
    Ok(())
}
```

## iControl REST protocol

[iControl REST protocol](../../../docs/guides/rest-protocol.md)

Set `BIGIP_HOST`, `BIGIP_TOKEN` and `BIGIP_POOL` (the fully qualified pool path).

```rust
use std::env;
use bigip_control::{
    api::Api,
    appliance::Appliance,
    managed::ReadShape,
    routes::RouteCatalog,
    transport::{Authentication, Client, Options},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let host = env::var("BIGIP_HOST")?;
    let token = env::var("BIGIP_TOKEN")?;
    let name = env::var("BIGIP_POOL")?;
    let api = Api::new(Client::new(&host, Authentication::Token(&token), &Options::default())?);
    let appliance = Appliance::connect(api)?;
    let endpoint = RouteCatalog::v21()
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}")
        .ok_or("pool route missing from catalogue")?
        .bind(&[&name])?;
    let response = appliance.read_endpoint(&endpoint, ReadShape::Object {
        kind: "tm:ltm:pool:poolstate",
        full_path: &name,
        projected: false,
    })?;
    println!("{:?}", response.value);
    Ok(())
}
```

To read a projected virtual directly, set `BIGIP_HOST`, `BIGIP_TOKEN`
and `BIGIP_VIRTUAL` (the fully qualified virtual path).

```rust
use std::env;
use bigip_control::{
    api::{Api, ObjectRequest, object_path},
    http::Method,
    transport::{Authentication, Client, Options},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let host = env::var("BIGIP_HOST")?;
    let token = env::var("BIGIP_TOKEN")?;
    let name = env::var("BIGIP_VIRTUAL")?;
    let api = Api::new(Client::new(&host, Authentication::Token(&token), &Options::default())?);
    let path = format!(
        "{}?$select=fullPath,generation,rules",
        object_path("/mgmt/tm/ltm/virtual", &name)
    );
    let response = api.object(ObjectRequest {
        method: Method::GET,
        path: &path,
        payload: None,
        kind: "tm:ltm:virtual:virtualstate",
        full_path: Some(&name),
        projected: true,
    })?;
    println!("{}", response.body());
    Ok(())
}
```

## Checked object lifecycle

[Checked object lifecycle](../../../docs/guides/object-lifecycle.md)

```rust
use serde_json::json;
use bigip_control::lifecycle::{Change, CheckedChange, Kind, ObjectId, Observation};

fn main() {
    let object = ObjectId {
        authority: "east".into(),
        partition: "Common".into(),
        kind: Kind::Rule,
        name: "/Common/App/example".into(),
    };
    let expected = Observation::VersionedAbsent {
        revision: "fixture-absence-1".into(),
    };
    let desired = json!({"source": "when HTTP_REQUEST { }"});
    let edit = CheckedChange {
        object: &object,
        expected: &expected,
        owner: "checkout",
        change: Change::Ensure(&desired),
    };
    assert!(edit.operations().is_some());
    assert!(edit.cooperative_fence().is_ok());
}
```
