# Managed appliance and drivers

[Stack manual](README.md) · [tmsh reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/) · [Projections](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/projection/index.html) · [Device API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/blocking/struct.Device.html)

Read one configuration authority through its designated writer. The managed
layer translates native names and result shapes into a common observation,
connection table or typed snapshot. Estate uses these results to compare the
planned state with the observed state.

## Select the source for one authority

Use a connected driver for a fresh [read](../glossary.rst#term-Observation). Use an archive for saved evidence. Load the object and the links you need. Inspect the resulting view before preparing any change.

<a id="guide-managed-appliance-flow-diagram"></a>

<!-- diagram: linked projection-flow -->

![Catalogue fields and native evidence enter the object model. The binding returns a typed view.](projection-flow.svg)

[Adaptor design](../design/api/adaptor.md) · [Python adaptor operations](../../bindings/python/docs/reference/adaptor/index.md) · [Diagram source](projection-flow.dot)

<a id="guide-managed-appliance-flow-example"></a>

Run the Python example with the binding installed. Check the printed listener address and default pool name.

```bash
python bindings/python/examples/adaptor/observe.py /Common/checkout --scf fixtures/checkout.scf
```

## Driver capabilities

| Driver | Usage | Coverage |
| --- | --- | --- |
| iControl REST | `driver::rest::RestDriver` over an HTTPS connection | Reads device identity and configuration. The REST statistics facet samples iRule timing and listener connections against the pinned member and build. |
| tmsh | `driver::tmsh::TmshDriver` over SSH or shell over REST | Reads a qualified rule, virtual server, pool or monitor. A named object read checks that the result matches the requested kind and path. Rust also provides [queries for any component](#use-any-tmsh-component). |
| Archive | `driver::archive::ArchiveDriver` over a byte source | Reads captured configuration and its provenance. Archive observations are historical. |
| Fixture | A scripted transport or typed read driver | Replays exact responses. It runs the error, recovery and change planning paths offline. |

Open the driver with `Adaptor::open` and select its authority with
`adaptor.device`. Call `device.load` with the object keys or kinds to retain
the observations, coverage and read diagnostics in a view.

Missing fields, unsupported kinds and unqualified absence can give an unknown
observation. If the plan must have a complete live observation, an unknown
observation blocks it.

## Names and structured reads

Rust callers give `Device::load` a `Read` that selects objects by key or kind.
The view keeps confirmed values, verified absence and unknown properties.
The same interface works with SSH, REST and archive drivers. Each driver
reports which fields it could read.
[Rust SSH walkthrough](../../crates/control/docs/index.md#read-managed-objects-over-ssh)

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

`stats::rest::RestSamples::connections` returns a `ConnectionTable` for a listener port. Each row
separates the client, the listener, the possible device address and the
origin. It keeps the receive and send counters on the correct leg. Endpoints
or counters that are absent stay optional.

For a device that is open, `Device::samples` gives this reader with the login
of its REST driver. Its `ltm_log` reads the LTM log from a time to now.

These fields describe the connection state. An analysis of latency must have
observations with their own times.
[Connection model](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/stats/rest/struct.Connection.html)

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
software, licence or platform of the device does not have returns the native
tmsh message in the error.

```rust,ignore
use bigip_control::{Call, driver::tmsh::query::Query};

let call = Call::new();
// List the pools through tmsh, and show their names.
let pools = Query::list("ltm pool".parse()?).run(&call, &carrier)?;
for pool in pools.entries.unwrap_or_default() {
    println!("{:?}", pool.name);
}
// `show` gives the state and the statistics, and `list` gives the configuration.
let state = Query::show("ltm pool".parse()?)
    .named("/Common/checkout")
    .run(&call, &carrier)?;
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
use bigip_control::driver::tmsh::change::{Command, Mode, Verb, Writer};
use bigip_control_protocol::driver::tmsh::SshWriter;

let writer = Writer::new(SshWriter::new(ssh_connection));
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

- `Mode::Validate` checks a transaction or a merge, and changes nothing.
- No function saves the configuration, unless you send `save sys config`.
- The writer sends each change one time. `ChangeError::delivery` tells if the device
  got it. After `MaybeDelivered`, read the object before you send the change again.
- An HTTPS writer uses the protocol’s `RestWriter`. It verifies the pinned member
  and software build before it sends a change.
- The process list of the device shows the arguments of a command. Thus a command
  with the value of a known secret field goes to tmsh as input over SSH, and the
  driver refuses it over REST. A merge with a secret must go over SSH, with an
  account that has a shell.
- `Command::named` refuses a pattern. To change more than one object, use
  `matching`, and read the objects with the same pattern first.
  tmsh reports success also if it finds no object.
- `merge` adds and changes settings. To remove a member of a list, run a
  `modify` with `delete` or `replace-all-with`.
- The driver refuses `from-editor` and `prompt-for-password`, because tmsh then waits
  for a person.
- `Command::to_file` writes the output of a `show` to a file in `/shared` on the
  device. tmsh accepts it only for some components, such as `sys connection`.

## Install and change an iApps LX block

An iApps LX package runs its own code on the BIG-IP. A preview shows the change of
the block, but not what the code does. For example, a template can have an input for
a host, and the package can then connect to that host. Read the source of a package
before you install it, and install only packages that you trust.

A change of the inputs starts from a block in the state `BOUND` or `UNBOUND`. If the
BIG-IP refuses what the package makes, the run is `refused` with
`bigip.commit.failed`, and the block is in the state `ERROR`. An update is then
refused with `bigip.preview.state`. To correct the block:

1. Deactivate it.
2. Update its inputs.
3. Activate it.

The library does not know which objects a block owns. Thus a direct change of such an
object has no warning, and the next update of the block can replace the change.

## Deploy a tenant of AS3

A program can deploy an AS3 declaration one tenant at a time. The library needs the feature `document-types`, and the account must be an administrator. The program is in [`as3_tenant.rs`](../../crates/control/examples/as3_tenant.rs).

1. `device.as3_workload(&declaration, tenant, owner, request_id)` makes the transaction. It does not use the device.
2. `change.compare(&call)` compares the declaration with the device. `load` does not do this, and a preview without a comparison is stopped with `bigip.preview.incomplete-baseline`.
3. `change.tenant_reviews()` and `change.preview()` show each object that AS3 makes, changes or deletes.
4. `change.commit(&call)` sends the request and waits for the AS3 task.

**A comparison is not only a read.** AS3 changes no object of the tenant. It makes and removes objects of its own, it keeps a record of the comparison, and it can write the ID of the comparison to its stored declaration.

**AS3 owns the full partition.** It deletes each object that is there and not in the declaration, also one that a person made. After the deployment, the owner has the partition. Another change in it is stopped with `bigip.ownership.other`, also a change of the same owner that does not go through AS3. A deployment is stopped in the same way if the partition has an object with a claim.

**A partition that AS3 has, without a claim.** AS3 can have a partition that this library did not deploy. The plan of a different change in a partition asks AS3 for it:

- AS3 has the partition: the plan stops with `bigip.ownership.other`.
- The account or the route cannot ask AS3: the plan goes on, with the warning `bigip.preview.as3-unchecked`.
- The read fails for another cause: the plan stops with `bigip.preview.incomplete-baseline`. Load again.

A device without AS3 gets one more read in ten minutes at most, and none for a change in `/Common`.

**What the program does as a step of its own.** The request does not save the configuration, and does not send it to a device group.

**Secrets.** A declaration has a token in place of each secret, with a version. The driver gets the value immediately before the request. AS3 encrypts a secret again for each request, so a comparison always shows it as changed.

**After a lost reply** the run is in doubt. `recover` looks for the AS3 task. If AS3 does not have the task any more, for example after a restart of its service, `recover` compares the same declaration with the device one time. The run is `satisfied` only if the device has the declaration. The library never sends the deployment again by itself. The same is true if AS3 stopped in the middle, for example because one of its own requests failed.

If the device still has none of the changes ten minutes after the request, `recover` ends the run as `refused`, and other tenants can deploy again. The time is longer if `max-script-run-time` of `sys scriptd` on the device is more than 510 seconds. Before that time, the message tells you how many seconds to wait. If the device has the tenant but AS3 lost its stored declaration, the run is `satisfied` and its audit names the stored declaration as open.

**Undo.** The undo of a first deployment removes the tenant. The undo of a later one deploys the earlier stored declaration again. There is no undo if someone changed the tenant after the run, or if the earlier declaration has a secret. The preview tells this before the change.

**Temporary files.** A deployment can make temporary files in `/var/config/rest/downloads`. When the run has a result, the library removes the files of its own request, over the iControl REST utility for `bash`. A file stays if one of these is true:

- it was there before the request
- a different AS3 request ran in the same time, or AS3 does not show the task any more
- AS3 names it without the tenant, for example the file of a WAF policy
- the account cannot use the utility

`run.temporary_files()` gives each file, and `removed` or the reason why it stays. While a run is in doubt, the library removes nothing, because AS3 can still use the files. A failure to remove a file does not change the result of the run.

A deployment needs a record of the lab for the exact versions of AS3 and of BIG-IP. Without one, `commit` stops with `bigip.qualify.capability` before it sends the request. There is no such record yet.

## Deploy an application of FAST

FAST makes an AS3 application from a template and its parameters. The library uses FAST only to make the application, and AS3 deploys it as in the section before this one. So the comparison, the preview, the recovery and the undo are the same. The program is in [`fast_application.rs`](../../crates/control/examples/fast_application.rs).

1. `RenderRequest::from_json(definition)` reads the name of the template and the parameters. A secret parameter is a token with a version.
2. `device.fast_render(&call, &request)` sends them to FAST and gives the application. FAST makes nothing on the device, and gets a marker in place of each secret.
3. `device.fast_workload(&rendered, owner, request_id)` makes the transaction. Then use `compare`, `preview` and `commit`.
4. `device.fast_retirement(tenant, application, owner, request_id)` removes one application.

**The other applications of the tenant** stay as AS3 has them. AS3 needs the full tenant in each request, so the driver reads the others immediately before the request and sends them back. The plan and the journal have only the one application. If someone changes the tenant after the comparison, the request is not sent.

**One owner for each tenant.** The owner has the full partition. Two owners cannot each have an application in one tenant.

**The page of FAST** shows the application, because the library writes the same data as FAST. It leaves out each secret parameter there, because FAST keeps the parameters as readable text. A person who changes the application on the page gives the secret again.

**What is refused:**

- a parameter that takes an address from an IPAM provider. Give an address.
- a template that puts a secret in a place that is not for a secret
- a parameter whose text changes the document in more than its own place. For a text with characters such as `"`, `\`, `,` or `: `, the library lets FAST render a second time with a plain text there, and compares the two results
- a template that makes a password of its own when you give none
- a parameter or a template with the text `&lt;` or `&gt;`, because the reply of FAST does not keep it apart from `<` or `>`
- a change of an application that FAST did not make
- the removal of the last application of a tenant. Use `device.as3_retirement`.

## Find a run that an earlier build reported as refused

Builds before `bigip-control-v1` could report a tmsh transaction as `refused`
when the device had committed a part of it. This needs a line that tmsh did not
accept. A run that this affected left its marker, a data group with a name that
starts with `bigip_fence_`, on the device. A run that the device really refused
has no marker. Committed runs have markers too, so compare them with the journal:

```bash
# The markers of the refused runs, from the journal directory
jq -r 'select(.state == "refused") | . as $run | .units[] | (., .joined[]?)
    | select(.fence != "") | [(.fence | split("/")[-1]), $run.id, $run.authority]
    | @tsv' JOURNAL/*.json | sort > refused.tsv

# The markers on the device, in bash on the BIG-IP
tmsh -q -c 'cd /; list ltm data-group internal recursive one-line' |
    grep -o 'bigip_fence_[0-9a-f_]*' | sort -u > markers.txt

# Each line is a run that changed the device
join -t $'\t' refused.tsv markers.txt
```

The record in the marker holds the ID of its run, in hexadecimal if the marker is
a record of `bigip_fences`. If it names another run, that run changed the device.

For each such run, read its objects again and compare them with the plan. The
journal does not change. Plan the missing part as a new change, or delete what
the run made. Then delete the marker. Without a journal, look in `/var/log/audit`
for a `Syntax Error` and a later `submit cli transaction` from the same `pid`.

## Find and repair a monitor with doubled backslashes

Builds before `bigip-control-v1` doubled each backslash when they wrote `send`,
`recv` or `recv-disable` of a monitor over tmsh, also in a revert. `\r\n` became
`\\r\\n`, and the run ended as committed. REST wrote the right text. The monitor
then sends a wrong request or looks for a wrong answer, so its members can go
down.

```bash
# In bash on the BIG-IP: each monitor with two backslashes together
for kind in {ltm,gtm}\ monitor\ {http,https,tcp,udp,dns,wap,mssql,mysql,oracle,postgresql}
do
    tmsh -q -c "cd /; list $kind recursive one-line" 2>/dev/null
done | grep -E ' (send|recv|recv-disable) ("([^"\\]|\\[^\\])*|[^" \\]([^ \\]|\\[^\\])*|)\\\\'
```

Two backslashes can also be intended: in a `recv` pattern, `\\` finds one
backslash. So compare each result with the text that you want, for example from
the plan, from an archive before the change, or from the preview of the run. Two
writes over tmsh by an earlier build can give four.

To repair one, set the right text again with this build, over tmsh or REST. It
reads the text as it is, so the preview shows the difference, and a program that
sets the same text on each run repairs the monitor by itself. Do not use the
revert of the run that did the damage: its journal can hold the wrong text.
Then check the monitor on the device:

```bash
tmsh list ltm monitor http /P/web send recv recv-disable
```

## Commands, artefacts and qualification

The appliance layer owns job intent, deadlines, readback and artefact
receipts. Use `Device::files` with `Artefact::Ucs` to make and fetch a verified
archive. UCS creation requires permission to save the running configuration.
`Fetched::write_private` writes the verified download to a new local file
with owner-only permissions on Unix. Device file removal is a separate
qualified operation.

The read of an SCF, UCS or QKView file that exists is a separate read-only
operation. Live PCAP collection and the managed start and stop of the profiler
have their own device qualification. A credential, a successful inventory read
or a saved snapshot gives no permission to create or update objects.

Callers that propose changes use
[checked lifecycle operations](object-lifecycle.md).
[Driver design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-managed-adapter.md)
·
[Artefact operations](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-workspace-sync.md#collect-scf-ucs-qkview-and-packet-captures)
