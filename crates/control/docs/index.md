# BIG-IP Rust bindings

[Getting started](getting-started.md) · [Read a snapshot](read-a-snapshot.md) · [Check a change](check-a-change.md) · [Errors and recovery](errors-and-recovery.md) · [Shared architecture](../../../docs/design/workspace.md)

Use the Rust packages to read BIG-IP configuration and to plan changes to it.

[Read-only archive drivers](../../../reference/rust/archive/index.html)

[API and driver coverage](../../../bindings/coverage.md)

[Manual index](../../../bindings/README.md) · [Stack manual](../../../docs/guides/README.md) · [Crate source](../src/lib.rs)

[iControl REST routes and methods](../../../reference/rust/rest/index.html) · [tmsh command and topic reference](../../../reference/rust/tmsh/index.html)

## Count scoped persistence records

Call `Device::persistence_count` with a `stats::persistence::PersistenceQuery`
on a device with a protected tmsh driver. Select a client or node IP, or the
exact pool, address and port for a member. The synchronous and asynchronous
device APIs share the same reader and return the physical member, build,
query, read start time and count.

[Persistence scope and completeness](../../../bindings/protocol/docs/connection-sample.md#count-scoped-persistence-records)

## API reference

Open the [complete crate reference](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/index.html).

`bigip-control` is the one package to import. Its modules come from smaller
packages that you can also use alone. For example, `bigip-planner` and
`bigip-orchestrator` plan a change and contain no network code.

| Layer | Reference | Direct example link |
| --- | --- | --- |
| HTTP transport | [transport](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/index.html) | [Client::new](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/transport/struct.Client.html#method.new) |
| REST protocol | [driver::rest](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/rest/index.html) | [RestDriver::inspect_endpoint](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/rest/struct.RestDriver.html#method.inspect_endpoint) |
| Managed appliance | [blocking::Device](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/blocking/struct.Device.html) | [Device::load](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/blocking/struct.Device.html#method.load) |
| Archive readers | [archive](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/archive/index.html) | [ArchiveDriver](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/archive/struct.ArchiveDriver.html) |
| Object lifecycle and estate | [lifecycle](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/lifecycle/index.html) · [estate](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/index.html) | [Plan::build](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/struct.Plan.html#method.build) |
| Application rollout | [application](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/index.html) | [Rollout::advance](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/struct.Rollout.html#method.advance) |
| Timing, profiling and bytecode | [profile](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/profile/index.html) | [disassemble](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/profile/fn.disassemble.html) |
| Linked objects and drafts | [object](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/object/index.html) · [load](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/load/index.html) · [order](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/order/index.html) | [View](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/object/struct.View.html) |
| Declarative API | [declared](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/declared/index.html) | [Plan::new](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/declared/struct.Plan.html#method.new) |
| Secrets | [secret](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/secret/index.html) · [agent](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/agent/index.html) | [SecretAgent::get](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/agent/struct.SecretAgent.html#method.get) |
| Encrypted journal | [journal](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/journal/index.html) | [DurableJournal::open](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/journal/struct.DurableJournal.html#method.open) |

## Example

```rust
use bigip_control::projection::{MonitorPolicy, MonitorPolicyError};

fn main() -> Result<(), MonitorPolicyError> {
    let policy = "min 1 of { /Common/tcp /Common/https }".parse::<MonitorPolicy>()?;
    assert_eq!(policy.projection()["minimum"], 1);
    Ok(())
}
```

For more examples of native drivers, archives, estate plans and simulated
releases, read the [Rust and Python walkthrough](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rust-python-examples.md).
The other languages share an [offline protocol](../../../bindings/protocol/docs/README.md). A Rust program does not use it.

[Rust management examples](stack-examples.md).

## Check the roles of an account

A driver over a connection with an account reads the login shell and the role
in each partition of that user at the first `qualify`. An operation that the
role does not permit gives `denied`, code `bigip.access.not-in-role`, before
anything is sent. `Connection::https` and `Connection::ssh` log in as their
account, and ask the credentials provider for its password at each login. Over
SSH, the reads of tmsh share one login. The library ends it at each change,
after 10 seconds with no request, and 60 seconds after the login. So for 60
seconds at most, requests can go on with a password that you withdrew.

```rust,ignore
let https = Connection::https("bigip.example:443", "tenant-op", &https::Options::default())?;
let providers = Providers::in_memory().credentials(vault);
let adaptor = blocking::Adaptor::open([("east-a", RestDriver::new(https))], providers)?;
```

For an account that cannot get a token, put it in each iControl REST request
with `https.with_account_in_each_request()`. The library then makes no login, and
asks the credentials provider for the password for each request. It never
changes to this by itself after a failed login.

The certificate of a device must come from a public certificate authority. The
`ca` of the options takes a `CaCertificates` with your own authorities, such as
that of your company. Then only those are trusted. The first call fails with
the code `bigip.transport.certificate` if the certificate is not from them, or
does not have the name or the address that you connect to in its subject
alternative name. The certificate that a new BIG-IP makes for itself normally
does not have it, so give the device its own certificate first.

```rust,ignore
let options = https::Options {
    ca: Some(https::CaCertificates::from_file("company-ca.pem")?),
    ..Default::default()
};
```

A list of drivers for one authority, such as
`Driver::from([Driver::from(TmshDriver::new(ssh)), Driver::from(RestDriver::new(https))])`,
reaches the device through each driver in that order.

A program that does not choose a driver gives connections. `Driver::over([https, ssh])`
takes the driver of each one, in this order:

```rust,no_run
use bigip_control::blocking::{Adaptor, Driver, Estate, Providers};
use bigip_control::model::{self, ltm};
use bigip_control::{Call, Error, Read, transport::Connection};

fn pools(https: Connection, ssh: Connection) -> Result<(), Error> {
    // HTTPS is first. SSH gives what iControl REST does not have.
    let adaptor = Adaptor::open([("east", Driver::over([https, ssh]))], Providers::in_memory())?;

    // Read two kinds from every device. A device can refuse one of them, for
    // example because of the role of the account.
    let read = Read::all_of(["ltm/pool", "ltm/rule"]).partial();
    for (name, view) in Estate::new(adaptor, vec![]).load(&Call::new(), read) {
        // A device that does not answer has an error here. Go on with the others.
        let view = match view {
            Ok(view) => view,
            Err(error) => {
                println!("{name}: {error}");
                continue;
            }
        };

        // A refused kind is an error with the reason of the device, and never an empty list.
        println!("{name}: {} pools", model::all::<ltm::Pool>(&view)?.len());
        for (kind, refusal) in view.refused() {
            println!("{name}: {} was refused: {}", kind.path(), refusal.message);
        }
    }
    Ok(())
}
```

A driver, a cache and a list of drivers are all a `Driver`, so they nest in any order:

| Tree | Use |
| --- | --- |
| `Driver::list([rest, tmsh])` | A read uses the first driver that answers. The next driver gives the fields that the first does not give, and answers if a request to the first was not sent. A write goes through the first driver that can carry it. |
| `driver.cached(options)` | `load` and `names` can give an answer that the cache kept. |
| `Driver::list([rest.cached(options), tmsh])` | Only the answers of iControl REST are kept. |
| `Driver::list([rest, tmsh]).cached(options)` | The joined answers are kept. |

This program puts a cache in front of a list:

<!-- example: source crates/control/examples/cached_drivers.rs -->

- **A cache is your choice.** Without `cached`, nothing is kept. The options give the
  maximum age and the memory. The data is in memory only, and secret values are not in it.
- **A write never uses a cache.** A transaction, its readback, an adoption and a recovery
  read from the device. Each write, file transfer and ConfigSync push of this adaptor
  empties the caches of all its devices. While a write runs or is in doubt, the caches of
  its device give nothing.
- **A cache does not see a change by another program,** such as the GUI or a ConfigSync
  that starts on a peer. Use `load_fresh`, `load_kept` with a shorter age, or
  `clear_caches`. With automatic ConfigSync, a peer can also get a write some seconds
  after the caches are empty.
- **A view can have answers of different ages.** `read_at` gives the time of the oldest one.
- **An estate load has the same three forms.** `Estate::load` can use the caches of each
  device, `load_fresh` cannot, and `load_kept` takes an age.
- **An archive does not go into a cache.** The driver opens the file one time, so open a
  new adaptor for a file that changed, also with `load_fresh`.
- **All drivers of a list must reach one device.** The list compares the version, the build
  and the base MAC before it uses a second driver, and before each write. If they are
  different, the code is `bigip.device.identity-changed`. An account of one partition
  sees no `/cm device` over tmsh, so the base MAC then comes from `/sys hardware`. A driver
  whose account sees neither cannot write in a list. The code is
  `bigip.device.identity-unknown`, and the message has the name of the driver.
- **Each driver has a name,** such as `rest` or `tmsh`, and the journal keeps the name
  for each change. Give a second driver of the same type a name with `named`. A recovery
  uses the driver with that name. If the device does not have it, the run stays in doubt with
  the code `bigip.recovery.driver`.

`device.identity(&call)?` is one small read that shows if the device answers.
`device.access(&call)?` gives the roles of the account. Use `sees_all_partitions` before
you mark a read with `whole`.

## Share one REST session between processes

BIG-IP limits the number of tokens for each user. A host that starts a process
for each task exports one session to a broker. The handle has the scope of its
authority and principal, and an expiry. The token and the password stay in the
broker, and only the exporter revokes the handle.

```rust,ignore
use bigip_control::driver::rest::broker::{Imported, LocalBroker, SessionHandle};

let broker = LocalBroker::new("/run/bigip/broker.sock");
let exported = broker.export(session, "east-a", "automation", Duration::from_secs(900))?;
let text = exported.handle().to_text(); // give it to the task as a secret

// In the task:
let handle = SessionHandle::parse(&text)?;
let driver = RestDriver::new(Connection::exchange(Imported::new(broker, "/run/bigip/broker.sock", handle)?));

// When the run ends, in the exporter:
exported.revoke();
session.close(&call)?;
```

## Move files and make artefacts

`Transfer` is the `FileTransfer` of one session. It selects a carrier for
each area from the access of the session: SFTP for an administrator with a
bash login, the REST file routes in parts, or base64 through the device
shell. A program gives an area of the catalogue and a file name, never a
path. After an upload, the digest on the device must be the digest of the
source; without a device shell, the file is `NotVerified`. A role of one
partition has no carrier: the device gets the content from a source URL.

```rust,ignore
use bigip_control::files::{Area, Bytes, Digest, FileName, FileTransfer, Transfer};

// Give the two ways to the device. The library uses the one that the area permits.
let transfer = Transfer::new(&access)
    .with_rest(exchange.clone(), &access)
    .with_shell(shell.clone(), &access);
// Write the file to the device, and compare its digest with that of the content.
let staged = transfer.upload(
    &call,
    &Area::new("shared-tmp"),
    &FileName::new("routes.txt")?,
    &mut Bytes::new(&content),
    &Digest::of(&content),
)?;
// Remove the file again.
transfer.remove(&call, &staged.file)?;
```

`SourceUrl::serve` serves one content one time, at a URL with a token. The
device must reach it from its management address. `files::artefact::make`
makes a UCS, an SCF, a qkview or a capture, and gives the file, its size and
its digest. A UCS saves the running configuration of all partitions first, so
it needs a permission: `true`, or `Permit` with `save`. A passphrase is a
secret reference. From a device in FIPS mode or Common Criteria mode, the
library gives out no UCS or SCF without encryption. Use a UCS with a passphrase,
or set `unencrypted_export` in `Permit`. The result then says that this
permission was used. The same permission is necessary while the db variable
`security.configexport` is `false`. The library never changes it.
`Fetched::write_private` verifies the digest and publishes the contents to a
new local file with owner-only permissions on Unix.

## Bind and inspect catalogue routes

From the repository root, run
`cargo run -p bigip-control --example route_catalogue`.
The example encodes the full path of a pool member in a route. It then reads an
OPTIONS response from a transport in memory. The HTTP status does not change on
its way to the caller.

<!-- example: source crates/control/examples/route_catalogue.rs -->

## Inspect a REST endpoint

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the repository
root, give a method, a route template from the catalogue and the resource keys.
Put query parameters after a second `--`, as `NAME=VALUE` arguments.

The catalogue pages list the methods that each route advertises. To read only
the response headers, use `HEAD`.

```sh
cargo run --locked -p bigip-control --example inspect_rest -- \
  GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

<!-- example: source crates/control/examples/inspect_rest.rs -->

## Parse a destination

`bigip_conf_tree::value::Destination` holds the address of a virtual server or
of a named pool member. The parser does not connect to a device. It keeps an
explicit route domain zero and the spelling of an explicit wildcard port. An IP
address and a DNS name are different variants of `Address`.

```sh
cargo run --locked -p bigip-control --example destination -- '/Common/apps/[2001:db8::1%0]:any'
```

<!-- example: source crates/control/examples/destination.rs -->

[Download the Rust example](../examples/destination.rs)

## Read a topology snapshot

A read session gets selected LTM and BIG-IP DNS fields from an SCF, UCS or
QKView. Give the format and the path of the snapshot. You can also give the
folder of the objects. The sample objects are in `/Tenant/App`.

```sh
cargo run --locked -p bigip-control --example archive_topology -- scf fixtures/archive-objects.scf
```

<!-- example: source crates/control/examples/archive_topology.rs -->

## Read managed objects over SSH

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Set
`BIGIP_KNOWN_HOSTS` to the path of your OpenSSH known-hosts file. If the SSH
service uses a different port from 22, set `BIGIP_SSH_PORT`.

```sh
cargo run --locked -p bigip-control --features ssh --example tmsh_topology -- /Common/checkout
```

The example reads LTM objects through the native tmsh carrier. It follows
full paths from the virtual server to its default pool, iRules and monitors
and reports the address, route domain and port from typed destination values.
Use `Adaptor::device` and `Device::load` to retain the same configuration as
a canonical view.

<!-- example: source crates/control/examples/tmsh_topology.rs -->

## Decode a saved timing response

From the repository root, run
`cargo run -p bigip-control --example rule_timing -- /Common/checkout fixtures/profiler/rule-timing.json`.
Each line of output gives an event, its executions, its minimum cycles and its
aborts. A dash shows that the response did not contain the counter.

<!-- example: source crates/control/examples/rule_timing.rs -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the repository
root, run
`cargo run -p bigip-control --example sample_timing -- /Common/checkout`.

`stats::rest::RestSamples::rule_timing` verifies the member and running build
before and after the read. It returns the appliance identity, the counters and
any native warning.

<!-- example: source crates/control/examples/sample_timing.rs -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Replace `19960` with
your listener port and run
`cargo run -p bigip-control --example sample_connections -- 19960`.

`stats::rest::RestSamples::connections` verifies the same identity and returns
separate counters for the client and origin legs.

<!-- example: source crates/control/examples/sample_connections.rs -->

## Sample from an open device

`Device::samples` gives the same reader for a device that is open. It uses the
first REST driver of the device and its login, so there is no second login. A
device without a REST driver gives `unsupported`.

`ltm_log` of this reader gives the LTM log from a time to now, with the newest
record first. A range without a record gives an empty text. When the log has too
many lines (10,000 on 21.1.0.4), the error is `bigip.log.too-many-lines`.

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example drafts a workload for one application and loads the
baseline to preview its creation or replacement.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`cargo run -p bigip-control --example declared -- /Common/shop`.

The draft uses `Device::declared_workload` with an explicit owner. After reviewing
the preview, pass `--apply` to commit through the journal. Set `BIGIP_JOURNAL`
to select a journal directory. The transaction requires a qualified build and
records the run and its outcome.

<!-- example: source crates/control/examples/declared.rs -->

[declared](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/declared/index.html) · [Rules and limits](../../../bindings/protocol/docs/declared.md)

## Use any tmsh component

`driver::tmsh::query::Query::run` reads any component over a native tmsh carrier.
Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`cargo run -p bigip-control --example tmsh_query -- 'ltm pool' /Common/web`.
This example uses the REST utility to read the pool.

<!-- example: source crates/control/examples/tmsh_query.rs -->

The raw driver can also validate and run a tmsh command. This example reads a
pool, validates a description change, sends it once and reads it back.

```sh
cargo run --locked -p bigip-control --example tmsh_change -- /Common/web maintained
```

<!-- example: source crates/control/examples/tmsh_change.rs -->

[tmsh](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/tmsh/query/index.html) · [Use any tmsh component](../../../docs/guides/managed-appliance.md#use-any-tmsh-component) · [Rules and limits](../../../bindings/protocol/docs/tmsh.md)

## Use secrets

Give the driver a resolver. The adaptor and everything above it have only a
`SecretToken`, and the driver gets the value immediately before it sends the change.
The example writes a password to a monitor, and makes sure that the device encrypted it.

Run `cargo run -p bigip-control --example write_secret -- "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source crates/control/examples/write_secret.rs -->

Implement `SecretResolver` for your store, or use a closure. `resolve` returns
`Ok(None)` if the store does not have the secret:

```rust
struct VaultSecretResolver {
    vault: VaultClient, // the client of your Vault library
}

impl SecretResolver for VaultSecretResolver {
    // The library calls this only when it needs the secret.
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
        let (path, field) = lookup.location.split_once('#').ok_or("no field")?;
        // Read the version that the reference names. A field that is not there gives `None`.
        let found = self.vault.read(path, lookup.version.as_deref())?;
        Ok(found.get(field).cloned().map(SecretValue::from))
    }
}
```

`Api::with_secrets` also fills each token in a payload that you send with `Api::change`,
and a tmsh `Writer` each `Argument::Secret`. To send requests with your own HTTP client,
implement `transport::Transport`.

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent::with_resolver` takes a resolver for each kind of source in
the map, and `SecretAgent::for_application` gives the resolver for a driver. The next
example makes sure that an agent can supply the secrets of a plan. It shows the size of
each value, or the reason for a refusal.

Run `cargo run -p bigip-control --example secrets -- agent.toml manifest.json`.

<!-- example: source crates/control/examples/secrets.rs -->

A host that has a value in memory, such as a Terraform ephemeral value, gives it
to a `SuppliedSecrets` for one call. `supply` keeps the value with the version
that the host set, and gives the token for the draft. The value stays in the
process, and a token of one instance never resolves through another. Put it
first in a `ChainSecretResolver`, before the store.

A `SecretValue` overwrites its memory when you drop it.

[secret](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/secret/index.html) · [Rules and limits](../../../bindings/protocol/docs/secrets.md)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`cargo run -p bigip-control --example pool_members -- /Common/backend`.

The native REST adaptor makes sure that the kind, the counts and the links
between pages are correct. Each member has its full name, and its endpoint if
the driver can resolve it.

To read the members and the monitor policy in one observation, add
`--with-monitor`. The example then reads `member_endpoints` and `monitor_policy`
in one observation.

<!-- example: source crates/control/examples/pool_members.rs -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`cargo run -p bigip-control --example monitor_timing -- /Common/tcp-check`.
The interval and the timeout are in seconds, and have one revision.

<!-- example: source crates/control/examples/monitor_timing.rs -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`cargo run -p bigip-control --example virtual_configuration -- /Common/frontend`.

The read returns the listener, the default pool and the iRules in order, with
one revision. If the REST driver cannot give all three, the result is unknown.
A virtual server with no pool or with an empty list of iRules is a valid result.

<!-- example: source crates/control/examples/virtual_configuration.rs -->

## Generated types for each kind

`bigip_control::model` has one module for each module of the catalogue, such
as `ltm`, `net` and `sys`. Each module has a cargo feature, such as
`model-ltm`. The feature `model` enables all modules. Enable only the modules
that you use, to keep the compile time short.

```toml
bigip-control = { version = "0.1", features = ["model-ltm"] }
```

Each kind has a type that reads an object of a view. Each kind that the
library can manage also has an edit type, which changes it through a
`blocking::Transaction`.

```rust,ignore
use bigip_control::model::{self, ltm};

// Load one pool. This is the only step that reads from the device.
let key = device.key(ltm::Pool::KIND, "/Common/checkout")?;
let view = device.load(&call, &[key.clone()])?;
let checkout: ltm::Pool = model::get(&view, &key)?;

// Read the method that selects a member. The value is None if the device does not set it.
let mode = checkout.load_balancing_mode()?;

// Read the ratio of one member. The key is the full path of the node and the port.
let ratio = checkout.members()?["/Common/web1:80"].ratio()?;

// Put two changes in one transaction. The device does not change yet.
let mut tx = device.transaction(None);
let mut edit = ltm::PoolEdit::new(&mut tx, &key)?;
edit.members().at("/Common/web1:80").set_ratio(5);
edit.clear_description();

// Send the changes. The device makes all of them or none of them.
tx.commit(&call)?;
```

A link gives the object that it names. This program goes from a virtual server
to its certificate and key, and shows if the two are a pair:

<!-- example: source crates/control/examples/certificate_path.rs -->

- A field gives `Ok(None)` when it is not set or is null. A value that is not
  there for another reason is an error with the object, the field and the source:
  `bigip.view.not-loaded` when the load did not read it, `bigip.view.not-provided`
  when the source never gives it or leaves it out at a default that is not known,
  and `bigip.view.not-readable` when the source has it and cannot read it. A value
  that does not fit the field gives `bigip.view.not-recognised`.
- A link to one kind gives the type of that kind, such as `ltm::Pool`. A link that
  can have more kinds gives `model::Any`, and `get::<ltm::ProfileTcp>()` gives it as
  a type. The method with the suffix `_name` gives only the path, and the load does
  not need the target for it.
- A list of links is a `model::Links`. Each link has its own result, so one object
  that is not there hides no other. `of::<ltm::ProfileClientSsl>()` gives the
  targets of one kind.
- `profiles()` of a virtual server gives the profiles. `profiles_links()` gives each
  link with its settings, such as the side of the connection.
- `used_by()` gives the objects of the view that link to an object.
- A field with fixed words is an enum. A word of a later version is `Other`. A field
  with two opposite words, such as `enabled` and `disabled`, is a `bool`.
- `model::all::<ltm::Pool>(&view)?` gives each pool in a view, by its full path.
  It is an error if the load did not read the kind, or if the device refused it.
  `ltm::Pool::try_from(object)` refuses an object of another kind.
- A field takes the name of the catalogue in snake case. A field with the name
  of a member, such as `name`, gets the suffix `_value`. A reserved word gets
  the suffix `_`, such as `type_`.
- A field that the device sets has no edit. Each other field has a `set_` and
  a `clear_` method. A parts field, such as `members`, gives a `PartsEdit`:
  `at(name)` edits one part, and `remove(name)` removes it.
- `bigip-control-generate rust crates/control/src/model` writes the modules.
  `runtime.rs`, `link.rs` and `tls.rs` in that folder are written by hand.

## Follow linked objects and plan changes

Each object has links to the objects that it uses, and `used_by` gives the objects
that use it. `load` reads them into a view that never changes. A `Draft` holds
changes to the view, and `order::plan` puts the changes in a safe order. The
library does not write these changes to a device.

Run `cargo run -p bigip-control --example objects --` with the path of
`checkout.conf` from `fixtures/objects`. Without a path, the example reads the
device in `BIGIP_HOST` over iControl REST. Change the names in the example to
your own.

A rename also changes the link in every user of the object. You cannot delete an
object that is in use, and the error lists its users. A device never proves that
an object is unused. To plan a deletion, read a UCS archive or the text of the
full configuration.

<!-- example: source crates/control/examples/objects.rs -->
