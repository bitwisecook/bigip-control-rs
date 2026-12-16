# iControl REST protocol

[Stack manual](README.md) · [iControl REST endpoint reference](https://clouddocs.f5.com/api/icontrol-rest/) · [REST API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/api/index.html)

`Api<T>` takes a transport and uses operation-specific decoders for native
iControl REST. It preserves native paths and transaction IDs. Managed names
and desired state belong to the layer above.


## Catalogued v21 reads

`RouteCatalog::v21()` exposes the paths and templates in the
[REST catalogue](../../reference/tcl/rest/index.html). Look up the canonical path, bind unescaped resource keys in path
order, and pass native query options separately. Availability depends on the target release, provisioned modules and credentials.

`Api::inspect_endpoint` exposes the status, headers and bytes for GET, HEAD
or OPTIONS. `Appliance::read_endpoint` takes an explicit response contract
for an object, one collection page, an exhaustively paged collection, a
statistics document or another native JSON document.
It uses the shared error classifier and pagination rules, and rechecks the
connected appliance identity before and after the read. The returned document
retains native field names. Existing typed iRule timing, connections and
attachment methods provide their operation-specific representations. Pool
monitor reads normalise single and all-of forms and apply the build-specific omission rule.

[Rust example](../../crates/bigip-control/docs/stack-examples.md#icontrol-rest-protocol)

An OPTIONS response lists advertised methods. Check resource properties,
effective permissions and task semantics separately. By default, the native
transport blocks live configuration mutations.

## Operations

| Family | Inputs and results |
| --- | --- |
| Identity and version | Read the device identity and software version/build. A managed session uses the identity and build to check snapshot ownership. |
| Objects and collections | Encode qualified paths with `object_path`. An object operation declares the expected kind and path. The collection result includes completeness. A failed or inconsistent page prevents a complete inventory. |
| Changes | `change` creates, modifies, replaces or deletes any resource. `Modify` changes only the fields in the payload. `Replace` gives the other fields their default values. |
| Stats and logs | Decode rule timing, connection rows and scoped log output. A verified empty log query returns `None`. |
| Transactions | `begin` opens a transaction, `enqueue_with_receipt` returns a receipt with the queue order, `commit` submits and `transaction_state` inspects. `transactions` and `transaction_commands` list what is open and what is in the queue. `move_transaction_command` and `remove_transaction_command` change the queue. `validate` examines a transaction and does not change the configuration. `commit_in_background` does not wait for the result. `discard` accepts only qualified absence as a transaction that does not exist. |
| Commands | `run_command` sends a tmsh command that has no HTTP method, and returns its text. Other commands are decoded by the expected state and output envelope. A successful response does not prove that the command was successful. |
| Tasks | Use a task for a command that takes longer than a request can. `create_task` prepares it and `start_task` starts it. Read `task` until the state is final, then read `task_result`. `discard_task` deletes the result and then the task. |
| File transfer | `download` validates sequential content ranges, totals and byte limits, then streams to the writer of the caller. `upload` sends a file in chunks, and compares the count of bytes that remain. The appliance job layer does the collection, the provenance and the cleanup. |

## Use a route that the catalogue does not have

The catalogue is for one release, and it contains only routes that a device or a
public document confirms. For a different route, use
`routes::bind_uncatalogued`. It gives an endpoint with the same encoding, and
all functions of `Api` accept it. Nothing shows that the route exists, so an
unknown route is an appliance error.

## Permit changes

`Options::access` sets what the HTTPS client can do. The default is
`Access::ReadOnly`, and the client then refuses changes, transactions, tasks,
commands and uploads before it sends them. `Access::ReadWrite` sends them all:

```rust
use bigip_control::{
    api::{Api, Change},
    http::HeaderMap,
    routes::RouteCatalog,
    transport::{Access, Authentication, Client, Options},
};
use serde_json::json;

fn describe(token: &str) -> Result<(), Box<dyn std::error::Error>> {
    let options = Options {
        access: Access::ReadWrite,
        ..Options::default()
    };
    let client = Client::new("bigip.example.test", Authentication::Token(token), &options)?;
    let pool = RouteCatalog::v21()
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}")
        .ok_or("unknown route")?
        .bind(&["/Common/web"])?;
    let payload = json!({"description": "Web servers"});
    Api::new(client).change(&pool, Change::Modify(&payload), HeaderMap::new())?;
    Ok(())
}
```

With this access, the role of the user on the appliance is the only limit:

- The client does not compare the object before the change, and it does not read
  it again after the change.
- A change is in the running configuration only. Run `save` on `sys/config` to
  keep it. Some services, such as the WAF, can save the full running
  configuration without a request, and they do it later than their answer.
- The appliance can ignore a precondition such as `If-Match`. A BIG-IP 21.1 pool
  ignores it.
- Not all services accept all methods. For example, a WAF policy accepts
  `Modify` and refuses `Replace`.

The sessions of `managed`, the adaptor and the language bindings always use
`Access::ReadOnly`. Their checked changes must have a backend that is qualified.

This read keeps the requested identity and selects only the fields needed by
the caller. The appliance's typed `attachments` method should normally own
this read.

[Rust example](../../crates/bigip-control/docs/stack-examples.md#icontrol-rest-protocol)

## Classifying answers

Read `api::Error` for delivery and class. Preserve the appliance message,
status, API error and parsed mcpd code for diagnosis. An empty log range,
an invalid iRule, a denied role and an unrecognised gateway response need
different handling even if they share an HTTP status.

| Class | Handling |
| --- | --- |
| `Accepted` | Expected response shape. For a submitted change, wait for terminal status and verify readback. |
| `Empty` | Valid empty result for that operation. |
| `NotFound` | Verified absence of the requested resource. The decoder accepts it only for GET and DELETE, with the error envelope and the message that the service uses for absence. |
| `Denied` | Privilege or scope failure. Retain the role diagnostic. |
| `Unauthenticated` | Authentication failure. Use the recognised issue to select recovery. |
| `Rejected` | The configuration daemon examined the change and refused it, and the configuration did not change. Examples are a name that exists, an object in use and a compile diagnostic. |
| `Busy` | A recognised transient response, for example the request limit of the web server. Apply a retry policy only when the operation lets you. |
| `Unrecognised` | The response shape cannot be classified for acceptance, retry or verified absence. |

## Read retries

The adapter can retry GET after a connection failure or a recognised
`Busy` response, for a maximum of three attempts. It uses `Retry-After`
when available and returns the response when the required delay exceeds
five seconds.
A transaction submission whose effect is uncertain belongs to
[readback and reconciliation](object-lifecycle.md#reconciliation), with its
original writer and transaction context.

Each service of the appliance has its own answer for an absent resource. An
unknown route and an object without statistics can also have the status 404.
The strict decoder reports these as `Unrecognised`, because they do not show
that the object is absent.
