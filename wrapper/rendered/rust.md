# BIG-IP Rust bindings

[Read-only archive drivers](rust-reference/archive/index.html)

[API and driver coverage](coverage.md)

[Manual index](../README.md) · [Stack manual](../layers/README.md) · [Crate source](../../rust/tcl-bigip-rest/src/lib.rs)

[iControl REST routes and methods](rust-reference/rest/index.html) · [tmsh command and topic reference](rust-reference/tmsh/index.html)

## API reference

Open the [complete crate reference](rust-api/tcl_bigip_rest/index.md).
Each module indexes its structs, enums, traits, functions, and constants.
Each object page links its fields, variants, associated items, and source.

| Layer | Reference | Direct example link |
| --- | --- | --- |
| HTTP transport | [transport](rust-api/tcl_bigip_rest/transport/index.md) | [Client::new](rust-api/tcl_bigip_rest/transport/struct.Client.md#method.new) |
| REST protocol | [api](rust-api/tcl_bigip_rest/api/index.md) | [Api::object](rust-api/tcl_bigip_rest/api/struct.Api.md#method.object) |
| Managed appliance | [appliance](rust-api/tcl_bigip_rest/appliance/index.md) · [managed](rust-api/tcl_bigip_rest/managed/index.md) | [MonitorPolicy](rust-api/tcl_bigip_rest/managed/enum.MonitorPolicy.md) |
| Archive readers | [archive](rust-api/tcl_bigip_rest/archive/index.md) | [ArchiveDriver](rust-api/tcl_bigip_rest/archive/struct.ArchiveDriver.md) |
| Object lifecycle and estate | [lifecycle](rust-api/tcl_bigip_rest/lifecycle/index.md) · [estate](rust-api/tcl_bigip_rest/estate/index.md) | [Plan::build](rust-api/tcl_bigip_rest/estate/struct.Plan.md#method.build) |
| Application rollout | [application](rust-api/tcl_bigip_rest/application/index.md) | [Rollout::advance](rust-api/tcl_bigip_rest/application/struct.Rollout.md#method.advance) |
| Timing, profiling and bytecode | [profile](rust-api/tcl_bigip_rest/profile/index.md) | [disassemble](rust-api/tcl_bigip_rest/profile/fn.disassemble.md) |
| Offline language protocol | [bindings](rust-api/tcl_bigip_rest/bindings/index.md) | [invoke](rust-api/tcl_bigip_rest/bindings/fn.invoke.md) |

## Example

```rust
use tcl_bigip_rest::bindings::invoke;

fn main() -> serde_json::Result<()> {
    let request = r#"{"version":1,"operation":"monitor_policy","input":"/Common/tcp"}"#;
    let response: serde_json::Value = serde_json::from_str(&invoke(request)?)?;
    assert_eq!(response["result"]["mode"], "all_of");
    Ok(())
}
```

For native driver reads, archive access, estate planning and rollout fixture
examples, use the [Rust and Python walkthrough](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rust-python-examples.md).
The [offline protocol](protocol/README.md) describes the cross-language wire format.

[Rust management examples](rust-api/stack-examples.md).

## Bind and inspect catalogue routes

Run `cargo run -p tcl-bigip-rest --example route_catalogue` from the checkout.
The example encodes a qualified pool member and reads an OPTIONS response
from an in-memory transport. The fixture returns its original HTTP status.

<!-- example: source rust/tcl-bigip-rest/examples/route_catalogue.rs -->

## Inspect a REST endpoint

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the checkout,
pass a method, a catalogue route template and any resource keys. Add query
parameters as `NAME=VALUE` arguments after a second `--`. The catalogue pages
list advertised methods. The example also accepts `HEAD` for direct
inspection when you need the response headers.

```sh
cargo run --locked -p tcl-bigip-rest --example inspect_rest -- \
  GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

<!-- example: source rust/tcl-bigip-rest/examples/inspect_rest.rs -->

## Parse a destination

`tcl_bigip_rest::managed::Destination` is the shared typed BIG-IP value.
Parse a virtual destination or a named pool-member address locally. The
parser preserves explicit route domain zero and the spelling of an explicit
wildcard port. It returns IP literals and DNS names as variants of `Address`.

```sh
cargo run --locked -p tcl-bigip-rest --example destination -- '/Common/apps/[2001:db8::1%0]:any'
```

<!-- example: source rust/tcl-bigip-rest/examples/destination.rs -->

[Download the Rust example](../../rust/tcl-bigip-rest/examples/destination.rs)

## Read a topology snapshot

Use the managed Rust session to read projected LTM and BIG-IP DNS fields
from an SCF, UCS or QKView. Pass the snapshot format, a path and optionally
the object folder. The sample objects use `/Tenant/App`.

```sh
cargo run --locked -p tcl-bigip-rest --example archive_topology -- scf wrapper/examples/archive-objects.scf
```

<!-- example: source rust/tcl-bigip-rest/examples/archive_topology.rs -->
## Read managed objects over SSH

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and
`BIGIP_KNOWN_HOSTS` to the connection settings and your OpenSSH known-hosts
file. Set `BIGIP_SSH_PORT` when the service uses a custom port.

```sh
cargo run --locked -p tcl-bigip-rest --features ssh --example tmsh_topology -- /Common/checkout
```

`ReadSession::ltm` exposes typed LTM reads through a read-only session.
A confirmed value carries a revision. The example follows qualified paths
from the virtual server to its default pool, iRules and monitors, and reads
the address, route domain and port from typed destination values. An unknown
property can be handled independently of other confirmed properties.

<!-- example: source rust/tcl-bigip-rest/examples/tmsh_topology.rs -->

## Decode a saved timing response

From the checkout root, run
`cargo run -p tcl-bigip-rest --example rule_timing -- /Common/checkout wrapper/examples/rule-timing.json`.
The output gives the event, execution count, minimum cycles and abort count.
A dash means the counter was absent.

<!-- example: source rust/tcl-bigip-rest/examples/rule_timing.rs -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the checkout
root, run
`cargo run -p tcl-bigip-rest --example sample_timing -- /Common/checkout`.
`ReadSession::profile_timing` verifies the appliance identity around the read
and returns it with the counters and any warning.

<!-- example: source rust/tcl-bigip-rest/examples/sample_timing.rs -->

## Audit catalogue requests

Run `make rest-request-report` to exercise each recorded GET, HEAD and
OPTIONS method through the Rust scripted transport. The test verifies the
request method, encoded object keys and query values. The response is a
synthetic HTTP exchange. Run `make coverage-inventory` to check the report
against the catalogue and export the verified request keys.

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p tcl-bigip-rest --example sample_connections -- 19960` with
your listener port. The sample verifies the device identity and separates
the client and origin legs.

<!-- example: source rust/tcl-bigip-rest/examples/sample_connections.rs -->

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p tcl-bigip-rest --example pool_members -- /Common/backend`.
The native REST adaptor checks the collection kind, counts and continuation
paths. Members retain their qualified names and any resolvable endpoints.

Pass `--with-monitor` to call `LtmReader::pool_configuration` and read the members
and structured monitor policy in a single typed observation.

<!-- example: source rust/tcl-bigip-rest/examples/pool_members.rs -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p tcl-bigip-rest --example monitor_timing -- /Common/tcp-check`.
The interval and timeout are in seconds. The read retains the revision.

<!-- example: source rust/tcl-bigip-rest/examples/monitor_timing.rs -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run
`cargo run -p tcl-bigip-rest --example virtual_configuration -- /Common/frontend`.
The managed read returns the listener, optional pool and ordered iRule links
with a single revision. The REST driver requires all three fields to be
present. An explicit empty iRule list and an unset pool are valid results.

<!-- example: source rust/tcl-bigip-rest/examples/virtual_configuration.rs -->

## Follow linked objects and plan changes

Every object links to the others it uses, and `used_by` gives what uses it. `load` reads
them into a view that never changes. A `Draft` holds changes to it, and `order::plan` puts them in a safe order.
Nothing here writes to a device.

Run `cargo run -p tcl-bigip-rest --example objects --` with the path of `checkout.conf` from `rust/tcl-bigip-rest/tests/fixtures/objects`.
Without a path, it reads the device in `BIGIP_HOST` over iControl REST.
Change the names in the example to your own.

A rename reaches every user of the object. An object that is in use cannot be deleted, and the error lists its users. A live device never proves that an object is unused, so plan deletions from a UCS archive or the whole configuration as text.

<!-- example: source rust/tcl-bigip-rest/examples/objects.rs -->
