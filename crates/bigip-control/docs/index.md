# BIG-IP Rust bindings

[Read-only archive drivers](../../../reference/rust/archive/index.html)

[API and driver coverage](../../../bindings/coverage.md)

[Manual index](../../../bindings/README.md) · [Stack manual](../../../docs/guides/README.md) · [Crate source](../src/lib.rs)

[iControl REST routes and methods](../../../reference/rust/rest/index.html) · [tmsh command and topic reference](../../../reference/rust/tmsh/index.html)

## API reference

Open the [complete crate reference](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/index.html).
Each module indexes its structs, enums, traits, functions, and constants.
Each object page links its fields, variants, associated items, and source.

`bigip-control` is the one package to import. It re-exports the modules of
smaller packages, which can also be used alone. For example, `bigip-model` and
`bigip-orchestrator` can plan a change without any network code.

| Layer | Reference | Direct example link |
| --- | --- | --- |
| HTTP transport | [transport](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/index.html) | [Client::new](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/struct.Client.html#method.new) |
| REST protocol | [api](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/api/index.html) | [Api::object](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/api/struct.Api.html#method.object) |
| Managed appliance | [appliance](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/appliance/index.html) · [managed](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/managed/index.html) | [MonitorPolicy](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/managed/enum.MonitorPolicy.html) |
| Archive readers | [archive](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/archive/index.html) | [ArchiveDriver](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/archive/struct.ArchiveDriver.html) |
| Object lifecycle and estate | [lifecycle](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/lifecycle/index.html) · [estate](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/index.html) | [Plan::build](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/struct.Plan.html#method.build) |
| Application rollout | [application](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/index.html) | [Rollout::advance](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/struct.Rollout.html#method.advance) |
| Timing, profiling and bytecode | [profile](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/profile/index.html) | [disassemble](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/profile/fn.disassemble.html) |
| Linked objects and drafts | [object](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/object/index.html) · [load](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/load/index.html) · [order](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/order/index.html) | [View](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/object/struct.View.html) |
| Encrypted journal | [journal](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/journal/index.html) | [DurableJournal::open](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/journal/struct.DurableJournal.html#method.open) |

## Example

```rust
use bigip_control::managed::{MonitorPolicy, MonitorPolicyError};

fn main() -> Result<(), MonitorPolicyError> {
    let policy = MonitorPolicy::parse("min 1 of { /Common/tcp /Common/https }")?;
    assert_eq!(policy.projection()["minimum"], 1);
    Ok(())
}
```

For native driver reads, archive access, estate planning and rollout fixture
examples, use the [Rust and Python walkthrough](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rust-python-examples.md).
The other languages share an [offline protocol](../../../bindings/protocol/docs/README.md), which Rust programs do not need.

[Rust management examples](stack-examples.md).

## Bind and inspect catalogue routes

Run `cargo run -p bigip-control --example route_catalogue` from the checkout.
The example encodes a qualified pool member and reads an OPTIONS response
from an in-memory transport. The fixture returns its original HTTP status.

<!-- example: source crates/bigip-control/examples/route_catalogue.rs -->

## Inspect a REST endpoint

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the checkout,
pass a method, a catalogue route template and any resource keys. Add query
parameters as `NAME=VALUE` arguments after a second `--`. The catalogue pages
list advertised methods. The example also accepts `HEAD` for direct
inspection when you need the response headers.

```sh
cargo run --locked -p bigip-control --example inspect_rest -- \
  GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

<!-- example: source crates/bigip-control/examples/inspect_rest.rs -->

## Parse a destination

`bigip_control::managed::Destination` is the shared typed BIG-IP value.
Parse a virtual destination or a named pool-member address locally. The
parser preserves explicit route domain zero and the spelling of an explicit
wildcard port. It returns IP literals and DNS names as variants of `Address`.

```sh
cargo run --locked -p bigip-control --example destination -- '/Common/apps/[2001:db8::1%0]:any'
```

<!-- example: source crates/bigip-control/examples/destination.rs -->

[Download the Rust example](../examples/destination.rs)

## Read a topology snapshot

Use the managed Rust session to read projected LTM and BIG-IP DNS fields
from an SCF, UCS or QKView. Pass the snapshot format, a path and optionally
the object folder. The sample objects use `/Tenant/App`.

```sh
cargo run --locked -p bigip-control --example archive_topology -- scf fixtures/archive-objects.scf
```

<!-- example: source crates/bigip-control/examples/archive_topology.rs -->
## Read managed objects over SSH

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and
`BIGIP_KNOWN_HOSTS` to the connection settings and your OpenSSH known-hosts
file. Set `BIGIP_SSH_PORT` when the service uses a custom port.

```sh
cargo run --locked -p bigip-control --features ssh --example tmsh_topology -- /Common/checkout
```

`ReadSession::ltm` exposes typed LTM reads through a read-only session.
A confirmed value carries a revision. The example follows qualified paths
from the virtual server to its default pool, iRules and monitors, and reads
the address, route domain and port from typed destination values. An unknown
property can be handled independently of other confirmed properties.

<!-- example: source crates/bigip-control/examples/tmsh_topology.rs -->

## Decode a saved timing response

From the checkout root, run
`cargo run -p bigip-control --example rule_timing -- /Common/checkout fixtures/profiler/rule-timing.json`.
The output gives the event, execution count, minimum cycles and abort count.
A dash means the counter was absent.

<!-- example: source crates/bigip-control/examples/rule_timing.rs -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the checkout
root, run
`cargo run -p bigip-control --example sample_timing -- /Common/checkout`.
`ReadSession::profile_timing` verifies the appliance identity around the read
and returns it with the counters and any warning.

<!-- example: source crates/bigip-control/examples/sample_timing.rs -->

## Audit catalogue requests

Run `make rest-request-report` to exercise each recorded GET, HEAD and
OPTIONS method through the Rust scripted transport. The test verifies the
request method, encoded object keys and query values. The response is a
synthetic HTTP exchange. Run `make coverage-inventory` to check the report
against the catalogue and export the verified request keys.

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p bigip-control --example sample_connections -- 19960` with
your listener port. The sample verifies the device identity and separates
the client and origin legs.

<!-- example: source crates/bigip-control/examples/sample_connections.rs -->

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p bigip-control --example pool_members -- /Common/backend`.
The native REST adaptor checks the collection kind, counts and continuation
paths. Members retain their qualified names and any resolvable endpoints.

Pass `--with-monitor` to call `LtmReader::pool_configuration` and read the members
and structured monitor policy in a single typed observation.

<!-- example: source crates/bigip-control/examples/pool_members.rs -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p bigip-control --example monitor_timing -- /Common/tcp-check`.
The interval and timeout are in seconds. The read retains the revision.

<!-- example: source crates/bigip-control/examples/monitor_timing.rs -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run
`cargo run -p bigip-control --example virtual_configuration -- /Common/frontend`.
The managed read returns the listener, optional pool and ordered iRule links
with a single revision. The REST driver requires all three fields to be
present. An explicit empty iRule list and an unset pool are valid results.

<!-- example: source crates/bigip-control/examples/virtual_configuration.rs -->

## Follow linked objects and plan changes

Every object links to the others it uses, and `used_by` gives what uses it. `load` reads
them into a view that never changes. A `Draft` holds changes to it, and `order::plan` puts them in a safe order.
Nothing here writes to a device.

Run `cargo run -p bigip-control --example objects --` with the path of `checkout.conf` from `fixtures/objects`.
Without a path, it reads the device in `BIGIP_HOST` over iControl REST.
Change the names in the example to your own.

A rename reaches every user of the object. An object that is in use cannot be deleted, and the error lists its users. A live device never proves that an object is unused, so plan deletions from a UCS archive or the whole configuration as text.

<!-- example: source crates/bigip-control/examples/objects.rs -->
