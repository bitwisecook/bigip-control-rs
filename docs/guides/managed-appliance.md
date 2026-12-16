# Managed appliance and drivers

[Stack manual](README.md) · [tmsh reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/) · [Managed API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/managed/index.html) · [Appliance API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/appliance/index.html)

Read one configuration authority through its designated writer. The managed
layer translates native names and result shapes into a common observation,
connection table or typed snapshot. Estate uses these results to compare the
planned state with the observed state.

## Driver capabilities

| Driver | Usage | Coverage |
| --- | --- | --- |
| iControl REST | `Appliance::connect(Api::new(transport))` | iRule source and ordered attachments with the device identity, log and profiling reads, and connection statistics. Qualified estate projections for rule source and virtual server attachments. |
| tmsh | `ReadSession::open(SshConnection { … })` | Reads a qualified rule, virtual server, pool or TCP monitor over SSH, or with `RestConnection { tmsh: true, … }`. The decoder accepts only output with exactly one stanza that matches the requested kind and path. In Rust, it also [reads and changes any component](#use-any-tmsh-component). |
| Archive | `ArchiveDriver::open(path, format, passphrase)` | Reads captured projections, inventory and provenance. Archive observations are historical. |
| Fixture | A scripted transport or typed read driver | Replays exact responses. It runs the error, recovery and change planning paths offline. |

`ReadDriver::observe` takes the writer, the object identity and the requested
projection. `ReadError` keeps the REST classification and delivery where they
exist. If a caller must have the read failure of each object, use
`Plan::preview_readers`.

Missing fields, unsupported kinds and unqualified absence can give an unknown
observation. If the plan must have a complete live observation, an unknown
observation blocks it.

## Names and structured reads

Rust callers can bind `ReadSession::ltm` to an authority and give an
`ObjectPath` to each typed read. `LtmRead` keeps confirmed values, verified
absence and unknown properties. The same interface takes an SSH, REST or
archive session. Each driver sets which properties it can find.
[Rust SSH walkthrough](../../crates/bigip-control/docs/index.md#read-managed-objects-over-ssh)

The managed names `source` and `rule_paths` map to `apiAnonymous` and `rules`
in REST. The order of attachments stays the same. If the operation decoder
accepts the projected read, an omitted rule list means an empty list. When you
change from one read driver to another, use the same managed names.

The text output of tmsh omits an empty rule list. Thus a tmsh driver cannot
prove that a virtual server has no iRules, and gives an unknown observation.

The monitor expression of a pool becomes a tagged `MonitorPolicy`. Its forms
are inherited, disabled, all-of, and at-least with a threshold. Keep the
threshold and the specific monitor paths. Do not reduce an expression to a
Boolean.
[Monitor policy example](../../bindings/protocol/docs/monitor-policy.md)

`ConnectionDriver` returns a `ConnectionTable` for a listener port. Each row
separates the client, the listener, the possible device address and the
origin. It keeps the receive and send counters on the correct leg. Endpoints
or counters that are absent stay optional.

These fields describe the connection state. An analysis of latency must have
observations with their own times.
[Connection model](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/managed/struct.Connection.html)

## Read an object or stats

On a configured and authorised device, use SSH for tmsh projections and native
iControl REST for connection statistics. The CLI reference describes the flags
and how the CLI gets credentials.

```sh
f5-query tmsh-read virtual /Common/checkout --via ssh --host bigip.example.net \
  --field destination --field rule_paths
f5-query profile connections 443 --host bigip.example.net
```

The HTTPS tmsh carrier sends a typed, read-only `tmsh list` through the REST
utility. The transport accepts this narrow request and rejects generic write
requests. The device credentials must have permission to use the REST utility.

## Use any tmsh component

All native bindings have this interface, and the examples here are in Rust. The
[tmsh page](../../bindings/protocol/docs/tmsh.md) gives the names in each language. A `Query` runs `list`, `show` or `help`
for any component, and has no list of permitted names. A component that the
software, licence or platform of the device does not have gives
`ReadError::TmshRefused` with the message of tmsh.

```rust,ignore
use bigip_control::managed::tmsh::Query;

let pools = session.tmsh(&Query::list("ltm pool".parse()?))?;
for pool in pools.entries.unwrap_or_default() {
    println!("{:?}", pool.name);
}
let state = session.tmsh(&Query::show("ltm pool".parse()?).named("/Common/checkout"))?;
```

- Without `named`, the query reads the objects in all folders.
- `Output::text` is the text of tmsh. `Output::entries` is `None` if this text is a
  table or a message, not objects.
- The text can contain encrypted passwords. Do not write it to a log.
- A module such as `ltm` selects all its components, and `Component::root()`
  selects all modules.
- `matching` reads each object that agrees with a pattern. `named` reads one
  object, and refuses a pattern.
- `without_defaults` gives the settings as a saved configuration has them.
- One read can send more than one tmsh command, because components accept
  different options.

A `Writer` changes the device. **Only the role of the account limits it.** A read
session has no `Writer`, so a program must make one explicitly.

```rust,ignore
use bigip_control::managed::tmsh::{Command, Mode, Verb, Writer};

let writer = Writer::new(ssh_connection);
let change = Command::new(Verb::Modify, "ltm pool".parse()?)
    .named("/Common/checkout")
    .argument("description")
    .argument("Checkout service");
writer.transaction(&[change], Mode::Validate)?;
```

| Function | Result |
| --- | --- |
| `run` | Sends one command. |
| `transaction` | Sends commands that the device applies together or not at all. |
| `merge` | Merges configuration text, for example an iRule. |
| `edit` | Gives the text of one object to your function, and merges the text that it returns. This is the `edit` command of tmsh. |
| `read` | Runs a `Query` through the same connection. |

- `Mode::Validate` checks a transaction or a merge, and changes nothing.
- No function saves the configuration, unless you send `save sys config`.
- The writer sends each change one time. `ChangeError::delivery` tells if the device
  got it. After `MaybeDelivered`, read the object before you send the change again.
- A `Writer` over HTTPS must have an `Api` whose `Client` has `Access::ReadWrite`.
  See [methods and delivery](transport.md).
- The process list of the device shows the arguments of a command. Thus a command
  with the value of a known secret field goes to tmsh as input over SSH, and the
  driver refuses it over REST. A merge with a secret must go over SSH, with an
  account that has a shell.
- `Command::named` refuses a pattern. To change more than one object, use
  `matching`, and read the objects with the same pattern first.
  tmsh reports success also if it finds no object.
- `edit` and `merge` add and change settings. To remove a member of a list, run a
  `modify` with `delete` or `replace-all-with`.
- The driver refuses `from-editor` and `prompt-for-password`, because tmsh then waits
  for a person.
- `Command::to_file` writes the output of a `show` to a file in `/shared` on the
  device. tmsh accepts it only for some components, such as `sys connection`.

## Commands, artefacts and qualification

The appliance layer owns job intent, deadlines, readback and artefact
receipts. UCS collection has a range-download path and a cleanup status. Each
native collection and deletion operation has its own gate.

The read of an SCF, UCS or QKView file that exists is a separate read-only
operation. Live PCAP collection and the managed start and stop of the profiler
have their own device qualification. A credential, a successful inventory read
or a saved snapshot gives no permission to create or update objects.

Callers that propose changes use
[checked lifecycle operations](object-lifecycle.md).
[Driver design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-managed-adapter.md)
·
[Artefact operations](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-workspace-sync.md#collect-scf-ucs-qkview-and-packet-captures)
