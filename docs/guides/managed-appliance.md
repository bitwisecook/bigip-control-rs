# Managed appliance and drivers

[Stack manual](README.md) · [tmsh reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/) · [Managed API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/managed/index.html) · [Appliance API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/appliance/index.html)

Read one configuration authority through its designated writer. The managed
layer translates native names and result shapes into a common observation,
connection table or typed snapshot. Estate uses these results to compare
planned and observed state.

## Driver capabilities

| Driver | Usage | Coverage |
| --- | --- | --- |
| iControl REST | `Appliance::connect(Api::new(transport))` | Device-stamped iRule source and ordered attachments, log and profiling reads, connection stats, and qualified estate projections for rule source and virtual attachments. |
| tmsh | `ReadSession::open(ReadConnection::Ssh { … })` | Read a qualified rule, virtual, pool or TCP monitor over SSH or with `ReadConnection::Rest { tmsh: true, … }`. The decoder needs exactly one stanza matching the requested kind and path. |
| Archive | `ArchiveDriver::open(path, format, passphrase)` | Read captured projections, inventory and provenance. Archive observations are historical. |
| Fixture | A scripted transport or typed read driver | Replay exact responses and exercise error, recovery and change planning paths offline. |

`ReadDriver::observe` takes the writer, object identity and requested
projection. `ReadError` retains REST classification and delivery where they
exist. Use `Plan::inspect` when a caller needs individual read failures.
Missing fields, unsupported kinds and unqualified absence can yield an
unknown observation. These are blockers when the plan needs a complete live observation.

## Names and structured reads

Rust callers can bind `ReadSession::ltm` to an authority and pass an
`ObjectPath` to each typed read. `LtmRead` preserves confirmed values,
verified absence and unknown properties. The same interface takes an SSH,
REST or archive session. Each driver determines which properties it can
establish.
[Rust SSH walkthrough](../../crates/bigip-control/docs/index.md#read-managed-objects-over-ssh)

The managed names `source` and `rule_paths` map to REST's `apiAnonymous`
and `rules`. Attachment order is preserved. An omitted declared rule list
is interpreted as empty when the operation decoder accepts the projected
read. Keep managed names consistent when switching between read drivers.

A pool's monitor expression becomes a tagged `MonitorPolicy`: inherited,
disabled, all-of, or at-least a threshold. Keep the threshold and specific
monitor paths rather than reducing an expression to a Boolean.
[Monitor policy example](../../bindings/protocol/docs/monitor-policy.md)

`ConnectionDriver` returns a `ConnectionTable` for a listener port.
Each row distinguishes client, listener, possible appliance address and
origin, and keeps receive/send counters on the proper leg. Absent endpoints
or counters remain optional. These fields describe connection state, and
latency analysis needs separately timed observations.
[Connection model](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/managed/struct.Connection.html)

## Read an object or stats

On a configured authorised device, use SSH for tmsh projections and native
iControl REST for connection stats. See the CLI reference for credential
resolution and flags.

```sh
f5-query tmsh-read virtual /Common/checkout --via ssh --host bigip.example.net \
  --field destination --field rule_paths
f5-query profile connections 443 --host bigip.example.net
```

The HTTPS tmsh carrier sends a typed, read-only `tmsh list` through the REST
utility. The transport permits this narrowly scoped request and rejects
generic write requests. Fixture coverage checks the command, output status
and the native SDK projection. Appliance credentials still need permission
to use the REST utility.

## Commands, artefacts and qualification

The appliance layer owns job intent, deadlines, readback and artefact
receipts. UCS collection has a range-download path and a cleanup status.
Native collection and deletion are gated by operation. Opening an existing SCF, UCS or QKView is a separate read-only
operation. Live PCAP collection and managed profiler start/stop have their
own device qualification boundaries. A credential, successful inventory
read or saved snapshot supplies no permission to create or update objects.

Callers that propose mutations use [checked lifecycle operations](object-lifecycle.md).
[Driver design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-managed-adapter.md) · [Artefact operations](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-workspace-sync.md#collect-scf-ucs-qkview-and-packet-captures)
