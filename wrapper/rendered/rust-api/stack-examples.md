# Rust management examples

[Rust manual](../rust.md)

## Transport

[Transport](../../layers/transport.md)

```rust
use tcl_bigip_rest::{
    api::Api,
    transport::{Authentication, Client, Error, Options},
};

fn client(authority: &str, token: &str) -> Result<Api<Client>, Error> {
    let connection = Client::new(authority, Authentication::Token(token), &Options::default())?;
    Ok(Api::new(connection))
}
```

## iControl REST protocol

[iControl REST protocol](../../layers/rest-protocol.md)

```rust
use tcl_bigip_rest::{
    appliance::Appliance,
    managed::{EndpointRead, ReadShape},
    routes::RouteCatalog,
    transport::Transport,
};

fn pool<T: Transport>(
    appliance: &Appliance<T>,
    name: &str,
) -> Result<EndpointRead, Box<dyn std::error::Error>> {
    let endpoint = RouteCatalog::v21()
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}")
        .ok_or("pool route missing from catalog")?
        .bind(&[name])?;
    Ok(appliance.read_endpoint(&endpoint, ReadShape::Object {
        kind: "tm:ltm:pool:poolstate",
        full_path: name,
        projected: false,
    })?)
}
```

```rust
use tcl_bigip_rest::{
    api::{Api, Error, ObjectRequest, object_path},
    http::Method,
    transport::Transport,
};

fn read_virtual(api: &Api<impl Transport>, name: &str) -> Result<(), Error> {
    let path = format!(
        "{}?$select=fullPath,generation,rules",
        object_path("/mgmt/tm/ltm/virtual", name)
    );
    let response = api.object(ObjectRequest {
        method: Method::GET,
        path: &path,
        payload: None,
        kind: "tm:ltm:virtual:virtualstate",
        full_path: Some(name),
        projected: true,
    })?;
    println!("{}", response.body()["fullPath"]);
    Ok(())
}
```

## Checked object lifecycle

[Checked object lifecycle](../../layers/object-lifecycle.md)

```rust
use serde_json::json;
use tcl_bigip_rest::lifecycle::{Change, CheckedChange, Kind, ObjectId, Observation};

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
