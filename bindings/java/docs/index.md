# BIG-IP Java binding

[Getting started](getting-started.md) · [Errors and recovery](errors.md) · [Declarative Onboarding](onboarding.md) · [Checked estate stages](estate-stages.md)

[Read-only archive drivers](../../../reference/java/archive/index.html)

[Browse tmsh commands and topics](../../../reference/java/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../src/io/github/bitwisecook/bigip/package-info.java)

The Java binding uses the native library in your JVM. Use [`Client`](client.md) for
local JSON requests and `Adaptor` for operations attached to a device. Use Java 21
or newer. From the binding folder, build the manual with
`javadoc --snippet-path examples -d api $(find src -name '*.java')`.

```java
import io.github.bitwisecook.bigip.Client;

public class Monitor {
    public static void main(String[] args) throws Exception {
        // Parse a monitor policy locally and print its reply.
        var client = new Client();
        System.out.print(client.invoke(
            "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}"));
    }
}
```

## Packages

Each layer has a package with the same name. The examples and the tests are in
folders with the same names.

| Package | Contents |
|---|---|
| `io.github.bitwisecook.bigip` | [`Client`](client.md), for local JSON requests through JNI |
| `io.github.bitwisecook.bigip.transport` | `Connection`, the transport to one authority. `Exchange`, `AsyncExchange`, `RestRequest` and `RestResponse`, for the HTTP client that you write, and `FixtureDevice` for tests |
| `io.github.bitwisecook.bigip.driver` | `Driver`, `RestDriver`, `TmshDriver`, `TmctlDriver`, `ArchiveDriver` with `ArchiveFormat`, and `TmuiDriver`. Also `RestMethod`, `Tmsh`, `TmshWriter` and `Declared` |
| `io.github.bitwisecook.bigip.model` | `Endpoint`, `MonitorPolicy`, `ObjectIdentity` and `ObjectPath`, the types of the values and of the links, such as `Address`, `Network`, `Link`, `Links` and `Ref`, and the base of the classes of the objects |
| `io.github.bitwisecook.bigip.model.ltm` and one package for each other module | A class for each kind of object, such as `Virtual`, `Pool` and `PoolEdit` |
| `io.github.bitwisecook.bigip.adaptor` | The front door: `Adaptor`, `AsyncAdaptor`, `Device`, `Transaction`, `Prepared`, `Run`, `Outcome`, `View` and `Providers`. Also `Estate` and [fleet TLS verification](getting-started.md#verify-a-fleet-tls-rollout) |
| `io.github.bitwisecook.bigip.errors` | `BigipException` and its subtypes, one for each class of the taxonomy |
| `io.github.bitwisecook.bigip.application` | `Application` |
| `io.github.bitwisecook.bigip.secret` | `SecretToken`, `SecretMap`, `SecretAgent` and the resolvers |
| `io.github.bitwisecook.bigip.profile` | `RuleTiming`, `TimingSample` and `ConnectionSample` |

## Open the front door

`Adaptor.open` takes a driver, or a list of drivers in order, for each authority,
and the `Providers`. A driver takes a `Connection`. Then
`adaptor.device(authority)` gives a device, `device.load` gives a view, and
`device.transaction` gives a transaction. A commit gives a durable run and its
outcome.

```java
// Make a connection. It opens at the first read. It has the account, and never the password.
var https = Connection.https("bigip.example:443", "admin");

// Give the function that finds the password. The library calls it at each login.
var providers = Providers.inMemory()
    .credentials((authority, account) -> Optional.of(SecretValue.of(vault.password(authority, account))))
    .secrets(resolver);

try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(https)), providers);
     // A second submit with the same request ID finds the same run, and does not change the device again.
     var tx = adaptor.device("east-a").transaction("change-1")) {
    // Read one pool with its members. The steps after this one use the view.
    var view = adaptor.device("east-a").load(Ref.to(Pool.class, "/Common/web"));
    var pool = view.get(Pool.class, "/Common/web");

    // Change the ratio of one member. The edit does not send the change.
    new PoolEdit(tx, pool).members().get("web1:80").setRatio(5);

    // Read the pool again as the baseline, and show the change before the write.
    tx.load();
    System.out.println(tx.preview().changes());

    // Send the change, and wait for its result. The outcome can write the old value back.
    var outcome = tx.commit();
    outcome.revert();
}
```

- **Connections.** A `Connection` is the transport to one authority:
  `Connection.https`, `ssh`, `shellOverRest`, `asmShell`, `file`, `bytes`, `fixture`
  or `exchange`. It holds no password: at each login, a driver asks the
  `credentials` function of the `Providers`, so a rotation needs no new connection.
  `withAccount(account)` gives a copy for another account.
- **Certificates.** The certificate of a device must come from a public certificate
  authority. Give `Connection.https` a `CaCertificates.ofFile` or `CaCertificates.ofPem`
  with your own authorities, such as that of your company. Then only those are trusted.
  The first call fails with the code `bigip.transport.certificate` if the certificate is
  not from them, or does not have the name or the address that you connect to in its
  subject alternative name. The certificate that a new BIG-IP makes for itself normally
  does not have it, so give the device its own certificate first.
- **Drivers.** `RestDriver` and `TmshDriver` read and write. `ArchiveDriver` reads a
  UCS, SCF or QKView. Its `withFormat(ArchiveFormat)` refuses another format, and
  `withPassphrase(SecretToken)` names the passphrase of an encrypted UCS, which the resolver of
  the `Providers` gives when the first read opens the file. `TmuiDriver` is only an option: `withTmui` of a REST or tmsh
  driver. Add `new TmctlDriver(shell)` alongside REST or tmsh to read statistics over a shell.
- **Statistics.** `device.statistics(view, "ltm/virtual")` reads against a view loaded from
  that device. `AsyncDevice.statistics` returns a `BigipFuture<String>`. Both give JSON with
  the full object keys, exact numeric values, and diagnostics for unmatched rows and refused
  fields. Unknown time or counter epoch is `null`. Use a JSON parser that keeps integer precision.
- **Views.** A `View` has the objects of one load, as [typed objects](#objects-and-links).
  `view.observation(key)` gives the facts below them: an `Observation` record, whose
  fields have a `FieldState` and an optional `Value`. A view does no I/O, and more than one
  thread can use it.
- **Edits.** `set`, `clear`, `pending`, `add`, `delete`, `converge` and `secret` do
  no I/O. `stored` gives the preview as JSON, and `device.restore` reads it, also in
  another adaptor.
- **Ownership.** `device.adopt(keys, Adoption.of(owner, actor, approval))` records a
  `Claim` of each existing object in the journal. It writes nothing to the device.
  `.managed(fields)` limits the claim to these fields. `.expected(view)` compares
  each object with the view of the review: a change gives `StaleException` with
  `bigip.adopt.changed`. `device.claims(keys)` reads the claims, and
  `device.relinquish(keys, owner, actor, approval)` ends them. `tx.setOwner(owner)`
  makes a transaction change objects for that owner. A claim of another owner is the
  blocker `bigip.ownership.other`, and a commit throws `ConflictException`. A
  transaction with no owner changes only unclaimed objects.
- **Steps with no inverse.** `preview().irreversible()` lists each step that a
  revert cannot undo, such as a secret write with no record of the old secret.
  Submit and commit refuse them with `bigip.qualify.irreversible` until
  `acceptIrreversible()`. `forbidIrreversible()` refuses them also after an accept,
  with `bigip.call.irreversible`. An outcome has the same two calls for its revert.
- **More than one driver.** A list, such as
  `List.of(new TmshDriver(ssh), new RestDriver(https))`, reaches one device through
  each driver in order. A live list may contain REST and tmsh drivers and tmctl for statistics.
  A configuration read uses the next driver only when the one before
  it did not send. A write goes through the first driver that carries the whole
  change. When no driver carries it, it runs as ordered groups, each in its own
  native transaction: `preview().groups()` lists them, and submit, commit and prepare
  refuse them with `bigip.plan.ordered` until `acceptOrdered()`. An outcome has
  `acceptOrdered()` for its revert. When two drivers give a field differently, the
  first driver wins: `observation.sourceOf(name)` gives the driver of a field,
  `observation.sources()` and `observation.differences()` give the fields of other
  drivers, and `view.differences()` lists each `SourceDifference`.
- **Caches.** `driver.cached(maxAge, maxBytes)` keeps configuration answers in memory.
  `device.load` always asks the device. `device.loadKept` permits an answer within both
  age limits. `device.names(Pool.class)` reads the names of a kind without the settings,
  and `namesKept` permits a kept answer. `view.readAt()` gives the time of the oldest
  answer. `device.caches()` gives a `CacheStatus` for each cache. Call
  `device.clearCaches()` after a change by another program. A transaction, a readback
  and a recovery never use a cache.
- **Names of drivers.** If an authority has two drivers of one type, give one of them
  another name with `withName`. A view gives the name as the source, and errors and the
  journal have it. A recovery needs the name that the run had.
- **Activation.** `activation(key, mode)` sets how the change of a WAF policy or an
  access profile that traffic uses goes into effect: `copy` stages a copy and
  switches to it, and `in-place` runs the store and the apply before the switch.
  `preview().inPlace()` lists each owner that changes in place. Another mode throws
  `InvalidException`, and another kind is the blocker `bigip.activation.kind`.
- **Warnings.** `preview().warnings()` lists what the plan cannot check and the
  program should. A warning blocks nothing.
- **Blocking calls.** The native call runs on a platform thread of the binding, with
  a `bigip_call` of the C ABI. Your thread waits with `get`, so a virtual thread
  parks. An interrupt cancels the call, keeps the interrupt flag and throws
  `CancellationException`.
- **Async calls.** `AsyncAdaptor` gives a `BigipFuture`, which is a
  `CompletableFuture`. `cancel`, and the limit of `orTimeout`, cancel the call.
  `orTimeout` gives `TimeoutException`. A future completes on the executor of the
  adaptor: by default, a new virtual thread.
- **Cancel.** A cancel ends the wait. Before the admission, it also ends the request:
  the core sends no change, and there is no run. After the admission, the run
  continues: `tx.run()` gives it, and `run.outcome()` waits for it.
- **Your code.** An `Exchange`, a `SecretResolver` or a `CredentialFunction` runs on the executor of its
  registration, by default a new virtual thread, never on a thread of the core. An
  exception of your code is "no answer" for the library. When one call is in
  progress, the exception is the cause of the error of that call.
- **Errors.** Each failure is an unchecked `BigipException`. It is sealed, so a
  `switch` can be complete. `retryable()` is the one retry question. An
  `InDoubtException` gives the run ID: keep it, and never send the change again.
  Each error has the typed fields of the record: `code()`, `errorClass()`,
  `retry()`, `retryAfter()`, `delivery()`, `operation()`, `target()`, `device()`,
  `source()`, `nativeInfo()` and `attempts()`. `getCause()` gives the error of the
  layer below. `RefusedException.step()` gives the step that the device refused.
  `PartialException.outcomes()` gives each item, and each failed item is also a
  suppressed exception. `BigipException.fromRecord(record)` makes the error of a
  record that you kept, with the same type and fields.
- **Null.** No method returns null. An absent value is an empty `Optional`. A
  method takes null only where its Javadoc says so.
- **Tests.** `FixtureDevice` is a device in memory. `Connection.fixture(device)`
  gives it to `RestDriver` through iControl REST and to `TmshDriver` through tmsh,
  and `FixtureDevice.answer` gives a request of your exchange to it and returns its
  response.

The test `bindings/java/test/adaptor/AdaptorTest.java` shows each call.
[Kotlin](../../kotlin/README.md) has `suspend` functions over the async form.

## Objects and links

Each kind of object has a class, such as `Virtual`, `Pool` and `FileSslCert`. Each field is a
method with the type of its value, and each link is a method that gives the other object. A
call here does no I/O: only `device.load` reads.

This program goes from a virtual server to the certificate and the key of its client SSL
profiles. It shows the serial number, and compares the two.

<!-- example: source bindings/java/examples/adaptor/BigipCertificatePath.java -->

| Method | Result |
|---|---|
| `view.get(Virtual.class, name)` | The object of a name. `NotFoundException` if the device does not have it |
| `view.find(Virtual.class, name)` | The same, as an `Optional` |
| `view.all(Virtual.class)` | Each object of a class. An empty list is a proof that the device has none |
| `view.object(key)` | The object of a key of any kind, as a `BigipObject` |
| `Ref.to(Virtual.class, name)` | The name of an object. It needs no view, and the object does not have to exist |

`device.load` takes classes, names from `Ref.to`, or `LoadOptions`. The paths of
`LoadOptions.follow` have the catalogue names of the fields, such as
`profiles.cert-key-chain.cert`. A followed link reads every object of the target's kind.

### Values

| Value on the BIG-IP | Java type |
|---|---|
| Text | `Optional<String>` |
| Integer | `OptionalLong` |
| `enabled` or `disabled`, `yes` or `no` | `Optional<Boolean>` |
| One word of a list | An enum of the class, such as `Pool.ServiceDownAction`. `UNRECOGNISED` is a word of a later version |
| An integer or a word, such as `indefinite` | `NumberOrWord`, a sealed interface |
| Date and time | `Optional<Instant>` |
| Address, address with port, network | `Address`, `Endpoint` and `Network`, each with its route domain |
| Destination of a monitor, such as `*:80` | `ProbeTarget` |
| Monitor rule | `MonitorRule` |

An empty value means that the field is not set on the device. A value that the view does not
have is always an exception, thus a program cannot mistake it for an empty one:

```java
try {
    // An empty value is an answer: the pool has no description.
    System.out.println(pool.description().orElse("no description"));
} catch (NotLoadedException unread) {
    // The load did not read the field. The device can have a description.
    System.err.println(unread.text());
}
```

A field that the driver cannot give has the code `bigip.view.not-provided` in place of
`bigip.view.not-loaded`. `fieldState(name)` gives the state without an exception.

### Links and parts

A field with one link has two methods. `server.defaultPool()` follows the link, and
`server.defaultPoolLink()` gives the link itself, which has the name also if the load did not
read the pool. A field with many links is a `Links`, which is a `List`:

```java
// The compiler knows the class of each target. An iRule list has only iRules.
for (var rule : server.rules()) {
    System.out.println(rule.name());
}

// A virtual server can have profiles of many kinds. Select one class, or use a switch.
for (var profile : server.profiles().ofType(ProfileClientSsl.class)) {
    System.out.println(profile.name());
}

// The loops above throw an exception at a link to an object that the load did not read.
// links() gives each link with its state, and names() gives only the names.
for (var link : server.profiles().links()) {
    System.out.println(link.name() + " " + link.isLoaded());
}

// Find the objects that use this certificate. If complete() is false, the load did not read
// every kind that can use it, thus an empty list is no proof.
var users = certificate.usedBy();
users.users().forEach(user -> System.out.println(user.owner() + " " + user.field()));
```

The parts of an object, such as the members of a pool, are a `Map` by name. A part has the
class of its kind, and `parent()` gives its object. A profile of a virtual server has settings
of its own, thus `server.profilesEntries()` gives these parts, and `server.profiles()` the
profiles.

Each object implements `BigipObject`, thus a `switch` with `case Pool p` selects a kind. It
must have a default case, because a later version can have more kinds. Two objects are equal if
their class, their key and their facts are equal.

### Changes

Each kind that the library can manage also has an edit class, such as `PoolEdit`:

```java
try (var tx = device.transaction()) {
    // Set some fields, and give one field its default. The compiler makes sure that each value
    // has the correct type. The edit does not send the change.
    new PoolEdit(tx, pool)
        .setDescription("checkout")
        .setServiceDownAction(Pool.ServiceDownAction.RESET)
        .clearSlowRampTime();

    // Change one member. A name without a partition is in the partition of the pool.
    new PoolEdit(tx, pool).members().get("web1:80").setRatio(5);

    // Set the pool of a virtual server. A name is sufficient, and an object is also correct.
    new VirtualEdit(tx, server).setDefaultPool(Ref.to(Pool.class, "/Common/web"));

    // Send all the changes in one transaction of the device.
    tx.commit();
}
```

A setter refuses null: use the `clear` method. A field that the device sets has no setter, and
a secret field takes a `SecretToken`. An edit has no getters, because the values are in the
object. `tx.add(Ref.to(Pool.class, name), fields)` creates an object, and `tx.delete(pool)`
deletes one.

`bigip-control-generate java` writes the classes from the catalogue. Do not edit them.
`Catalogue.DIGEST` is the digest of the catalogue. The test
`bindings/java/test/model/LinksTest.java` shows each call.

## API reference

[Handle errors and recover an admitted run](errors.md).

- [Typed endpoints and runnable example](../../../java-api/io/github/bitwisecook/bigip/model/Endpoint.html#parse(java.lang.String))
- [Client](client.md)
- [Client constructor](client.md#client)
- [Client.invoke](client.md#invoke)

[Operations and error codes](../../protocol/docs/README.md)

## Run the examples

The SDK has the source of each example in `java/examples`. Extract the SDK, and
compile the examples from its root folder. Then run one by its class name:

```sh
export CLASSPATH=packages/bigip-control-0.1.0.jar:java/classes
javac -d java/classes $(find java/examples -name '*.java')
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages BigipEndpoint
```

An example that connects to a device reads `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Set `BIGIP_REST_PORT` or `BIGIP_SSH_PORT` for another port. For SSH,
set `BIGIP_KNOWN_HOSTS` to the path of your OpenSSH known-hosts file. These examples
share one helper, which makes the driver and the `Providers`:

<!-- example: source bindings/java/examples/BigipConnect.java -->

## Read a saved configuration

Give an `ArchiveDriver` the path of an SCF, UCS or QKView, and open the adaptor with
it. `device.load` then gives a view, as from a device. The view stays valid after the
adaptor closes. A field that the file does not contain is not read, so its getter
throws an exception.

Run `BigipArchive FORMAT PATH` with the path of the file.

<!-- example: source bindings/java/examples/adaptor/BigipArchive.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/driver/ArchiveDriver.html)

## Read a topology through tmsh

The program reads a virtual server, and follows the links to its pool, its iRules and
its TCP monitors. Run `BigipTmsh /Common/checkout` with the full path of the virtual
server. Set `BIGIP_TMSH_TRANSPORT=rest` to use tmsh through iControl REST instead of SSH.

<!-- example: source bindings/java/examples/driver/BigipTmsh.java -->

## Use the raw layer of a driver

Views and transactions are the usual way to use a device. `RestDriver` and
`TmshDriver` also have methods for one native request each: `inspect`,
`sampleRuleTiming`, `sampleConnections` and the declared applications of iControl REST,
and `read` and `writer` of tmsh. They need no adaptor. Give them the `Providers` that
have the credentials of the account.

- Each call opens its own connection, and records nothing in the journal.
- An interrupt cancels the call, keeps the interrupt flag and throws
  `CancellationException`.
- A failure is a `BigipException`, as at the front door.

## Inspect iControl REST routes

`RestDriver.inspect` sends GET, HEAD or OPTIONS to a route of the catalogue. The
response contains the HTTP status, all the headers and the original bytes of the body.
An HTTP error status is also a response.

<!-- example: source bindings/java/examples/driver/BigipRest.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/driver/RestDriver.html#inspect(io.github.bitwisecook.bigip.driver.RestMethod,java.lang.String,java.util.List,java.util.Map))

## Preview a REST request target

`RestDriver.requestTarget` takes path components and a query map that have no URL
encoding, and returns the encoded target. It does not connect to a device.

<!-- example: source bindings/java/examples/driver/BigipRestTarget.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/driver/RestDriver.html#requestTarget(java.lang.String,java.util.List,java.util.Map))

## Decode a saved timing response

Give the example the full path of the iRule and the saved stats file. Each counter is
an `Optional<BigInteger>`, which is empty if the reply does not contain the
counter.

<!-- example: source bindings/java/examples/profile/BigipRuleTiming.java -->

## Sample timing from a connected rule

Give the example the full path of an iRule that has timing enabled. The sample
contains the identity of the device and the counters.

<!-- example: source bindings/java/examples/profile/BigipSampleTiming.java -->

[Java sampling reference](../../../java-api/io/github/bitwisecook/bigip/driver/RestDriver.html#sampleRuleTiming(java.lang.String))

## Look up connections across both legs

Use `RestDriver.lookupConnections` with a `ConnectionLookup` for a live,
bounded read. Select each endpoint by address, port, or both. Route domains
are optional and apply only to address matches.

```java
var query = new ConnectionLookup(Map.of(
    ConnectionLookup.End.CLIENT, ConnectionLookup.Match.address(
        InetAddress.getByAddress(new byte[] {(byte)192, 0, 2, 80}), OptionalLong.of(7)),
    ConnectionLookup.End.ORIGIN, ConnectionLookup.Match.port(8443)
), 200);
var sample = driver.lookupConnections(query, providers);
```

The observation retains the exact query, physical member, read-start time
and unsigned counters. An interrupted thread ends the wait, and an
out-of-scope reply throws `IntegrityException`.

[Java lookup reference](../../../java-api/io/github/bitwisecook/bigip/driver/RestDriver.html#lookupConnections(io.github.bitwisecook.bigip.profile.ConnectionLookup))

## Count scoped persistence records

Use `Device.persistenceCount` or `AsyncDevice.persistenceCount` with a
protected tmsh driver. Select a client, a node or an exact member of a fully
qualified pool. `Address.parse` preserves explicit route domains such as `%0`.

```java
var query = new PersistenceQuery.PoolMember("/Tenant/App/web", Address.parse("2001:db8::1%0"), 8443);
var count = device.persistenceCount(query);
```

The observation retains the physical member, build, query, host read time
and exact `BigInteger` count. Incomplete replies raise `IntegrityException`.
Cancel the async future to stop waiting for the read.

[Java persistence reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/Device.html#persistenceCount(io.github.bitwisecook.bigip.adaptor.PersistenceQuery))

## Refresh selected inventory collections

Use `RestDriver.inventorySet` to capture a fixed plan on one verified REST
member. Call `refresh` with the exact kinds and partitions affected by a
change. A successful wait publishes one revision. A failed or cancelled
native wait leaves the previous revision available.

```java
// Read the pools of Common, and keep them in a set.
var pool = new InventoryRequest("east-a", "ltm/pool", "Common",
    List.of("description"), 100, 1000);
try (var set = driver.inventorySet(List.of(pool)).join()) {
    var scope = new InventorySet.Scope("ltm/pool", "Common");
    // Read the same pools again, and show the time of the read.
    set.refresh(List.of(scope)).join();
    try (var snapshot = set.snapshot().join()) {
        System.out.println(snapshot.readAt());
    }
}
```

`projection` returns the retained rows and time for one collection.
`snapshot` opens an immutable view for local scans and links. Both are local.
Earlier snapshots and their scans remain usable after the set closes.

## Sample a connection table

Give the example a listener port. An address is an `InetAddress`. A counter is a `BigInteger`,
because a `long` has a sign.

<!-- example: source bindings/java/examples/profile/BigipSampleConnections.java -->

[Java sampling reference](../../../java-api/io/github/bitwisecook/bigip/driver/RestDriver.html#sampleConnections(int))

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Give the example the path of an application, such as `/Common/shop`.

`Declared.plan` opens no connection. The properties of an object are JSON text.
Draft changes with `Device.declaredWorkload` and a durable journal.
Load the baseline and review the preview before committing.

`Declared.compare` compares a declaration with a saved response. `Declared.rehearse`
runs a plan on a device in memory. A `Declared.DeclarationException` has the reason,
and a `Declared.ApplyException` has the outcome of a rehearsal. The reads of
`RestDriver` throw a `BigipException`.

<!-- example: source bindings/java/examples/driver/BigipDeclared.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/driver/Declared.html) · [Rules and limits](../../protocol/docs/declared.md)

## Deploy an AS3 tenant or an application of FAST

`Device.as3Workload` plans one tenant of an AS3 declaration as a transaction. The
declaration is JSON text. AS3 owns the full partition of the tenant, and deletes each
object that is there and not in the declaration. Call `compare` before the preview:
only a comparison on the device shows what AS3 changes.

```java
// Make a transaction for the tenant. This step does not use the device.
try (var change = device.as3Workload(declaration, "Shop", "example-shop", null)) {
    // Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
    change.compare();
    for (var review : change.tenantReviews()) review.changes().forEach(System.out::println);
}
```

`AsyncDevice` has the same calls.
For FAST, `Device.fastRender` renders a template, and `Device.fastWorkload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](../examples/adaptor/BigipAs3Tenant.java) has all the steps. The
[guide](../../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

The package `io.github.bitwisecook.bigip.document` has a package for each engine: `as3`, `onboarding` (DO),
`fast`, `iapps`, `iappslx` and `declarativeapi`. Each block of a document is an object of its class, and each
property has its type. No call here uses a device.

```java
// Read the declaration, and show what does not follow the types of AS3.
var declaration = As3Documents.parse(Files.readString(Path.of("declaration.json")));
declaration.findings().forEach(System.out::println);

// Find each HTTPS service, in all tenants and applications, and follow its link to a pool.
for (var service : declaration.all(ServiceHttps.class)) {
    service.pool().ifPresent(link -> System.out.println(switch (link) {
        case Reference.To<Pool>(var pool) -> pool.node() + ": " + pool.loadBalancingMode();
        case Reference.Device<Pool>(var device) -> "on the device: " + device.path();
        default -> link.toString();
    }));
}
```

- A property has the same name as in the document. A name that Java needs has `_` at its end: `class_()`.
- A property that is not there gives its default, or an empty `Optional`. `block.node().isGiven("label")` tells if the document gives it.
- A read of a value of a wrong type throws an `InvalidException`, and a read of a link to nothing throws a `NotFoundException`.
- `node()` has the place of a block: `path`, `name`, `parent`, `json` and `usedBy`. `tenant.objects().of(Application.class)` has the objects of one class with free names.
- A property with values of more than one form is an `Object`. Its documentation names the forms.
- `DeviceLink.find(view)` gives the object in a view that you loaded.
- `block.object()` of a DO document, and `resource.object()` of a Declarative API document, is the native object that the block sets.
- `As3Documents.parse(json, Pool.class)` reads one block that is not in a whole document.

[Example](../examples/document/BigipAs3Service.java)

## Use secrets

Supply a durable journal and a resolver with `Providers.journal(journal).secrets(resolver)`.
Add the write to a transaction using `Transaction.secret` and explicitly call
`acceptIrreversible` before applying the checked plan. The resolver gets the value
immediately before the write. The example verifies that the device stored a sealed
password for the monitor.

Set `BIGIP_HOST`, `BIGIP_USERNAME`,
`BIGIP_PASSWORD` and `BIGIP_JOURNAL`. When the BIG-IP certificate uses a private CA,
set `BIGIP_CA_FILE` to its PEM certificate. Set `SECRETS_DIRECTORY` to the directory
where the resolver looks for a file named `checkout-probe`. Set `SHOP_CHECKOUT_PROBE`
to resolve the secret from the environment before checking that directory.
Run `BigipWriteSecret "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/java/examples/secret/BigipWriteSecret.java -->

A `SecretResolver` has one method, `resolve`, so a lambda is also a resolver. Return an
empty `Optional` if the store does not have the secret. This one reads Vault with
Spring Vault:

```java
/** Reads a secret from Vault, immediately before the library writes it to the device. */
record VaultSecretResolver(VaultVersionedKeyValueOperations vault) implements SecretResolver {
    public Optional<SecretValue> resolve(SecretLookup lookup) {
        // The location has the path and the field, such as kv/shop/probe#password.
        var parts = lookup.location().split("#", 2);
        var version = lookup.version().map(Integer::valueOf).map(Version::from).orElse(Version.unversioned());
        // An empty result means that Vault does not have the secret. Then the change stops.
        return Optional.ofNullable(vault.get(parts[0], version))
            .map(Versioned::getData)
            .map(fields -> (String) fields.get(parts[1]))
            .map(SecretValue::of);
    }
}

// Give the resolver to the adaptor. The journal keeps a record of each change, and no secret.
var providers = Providers.journal(journal).secrets(new VaultSecretResolver(vault));
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a resolver for each kind of source in the map, and
`forApplication` returns the resolver for a transaction. The next example makes sure that
an agent can supply the secrets of a plan. It shows the size of each value, or the
reason for a refusal.

Give the example the path of a map and the path of a manifest.

<!-- example: source bindings/java/examples/secret/BigipSecrets.java -->

The resolvers run in Java. The transaction closes the resolved `SecretValue` and clears
its array. If you call `SecretAgent.get` directly, open the value in a `try` statement.
Java cannot clear a `String`. A refusal from the agent is a `SecretException` with a
`reason`.

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/secret/SecretResolver.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
To use iControl REST in place of SSH, set `BIGIP_TMSH_TRANSPORT=rest`. Run
`BigipTmshChange /Common/web "Web service"`.

<!-- example: source bindings/java/examples/driver/BigipTmshChange.java -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- `TmshDriver.writer` gives a `TmshWriter`. It sends a change with no baseline, preview or
  journal. Use a transaction of the front door when the catalogue has the kind.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- An `Argument.Block` is a list or a group of settings. An `Argument.Secret` is the place for
  a secret. The resolver of the `Providers` gives it. Only SSH accepts a secret.
- `BigipException.delivery` tells how far a change came. If it is `maybe-delivered`, read the
  objects before you send another change.

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/driver/TmshWriter.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write an exchange in Java

To send iControl REST requests with your own HTTP client, implement `Exchange`. It has
one method, `send`, which gets a `RestRequest` and returns a `RestResponse`. The library
makes the requests, checks the responses and puts the value of each secret in the
request.

The example uses the HTTP client of the JDK. It reads a pool and writes a password to a
monitor. Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and
`SHOP_CHECKOUT_PROBE`. Set `BIGIP_CA_FILE` when the device uses a private CA. Run `BigipDriver /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/java/examples/transport/BigipDriver.java -->

Give the exchange to `Connection.exchange`, and the connection to a `RestDriver`, for
reads and for transactions. Supply the resolver with `Providers.secrets`.

- Send each request one time, with a time limit, and do not follow a redirect.
- If `send` throws an exception, the error reports that the result is not known. The
  exception is the cause, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the array of the body when `send` returns.

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/transport/Exchange.html)

## Read a pool's configured members

Run `BigipPoolMembers /Tenant/Apps/backend` with the full path of a pool.

`Pool.members` gives the members of a loaded pool, by name. An empty map means that the
driver confirmed that the pool has no members. `Endpoint.poolMember` makes an endpoint of
the name and the address of a member. It has an `InetAddress` if the address is not a DNS
name.

With `--with-monitor`, the example also shows the revision, and the monitor policy that
`MonitorPolicy.parse` makes of `Pool.monitor`. One load gives all of them. If the pool
changes while the driver reads the pages, the load fails.

<!-- example: source bindings/java/examples/adaptor/BigipPoolMembers.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/model/ltm/Pool.html#members())

## Read TCP monitor timing

Run `BigipMonitorTiming /Common/tcp-check`. One load of a `MonitorTcp` gives the
interval, the timeout and the revision. The two times are in seconds.

<!-- example: source bindings/java/examples/adaptor/BigipMonitorTiming.java -->

## Read a virtual server's configuration

Run `BigipVirtualConfiguration /Common/frontend`. One load gives the listener, the
optional path of the pool and the paths of the iRules, with one revision. A field that
the driver did not read throws `NotLoadedException`.

To read through tmsh with the same HTTPS account, put `--tmsh` at the end.

<!-- example: source bindings/java/examples/adaptor/BigipVirtualConfiguration.java -->

## Rehearse an estate transaction

![Java applies LTM changes and compensates them when DNS publication is refused.](../examples/estate.svg)

Extract the Java SDK. The [native estate
reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/Estate.html#rehearse(java.nio.file.Path))
shows the command to run this program with the checkout estate fixture. The
program runs in memory and does not write to a device. Use `--preview` to print
the necessary actions and their prerequisites. A rehearsal prints the blockers,
the writes and the objects that the rollback did not put back.

<!-- example: source bindings/java/examples/estate/BigipEstate.java -->

## Plan a two-site canary

![Java plans an east canary before promotion at both sites.](../examples/canary.svg)

Extract the Java SDK. The [native application
reference](../../../java-api/io/github/bitwisecook/bigip/application/Application.html#plan(java.nio.file.Path))
shows the command to run this program with the checkout release fixture. The
plan contains immutable records for the stages, the objects, their prerequisites
and the traffic weights.

<!-- example: source bindings/java/examples/orchestrator/BigipRollout.java -->

## Inspect a catalogue route

[Browse iControl REST routes and their
methods](../../../reference/java/rest/index.html) for the build instructions and
the command for each route. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=target/inspect-java/jni -cp target/inspect-java/classes bindings/java/examples/driver/BigipInspectRest.java GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Put query parameters after `--`, as `NAME=VALUE` pairs. The program prints the
HTTP status, all the headers and the original bytes of the body.

<!-- example: source bindings/java/examples/driver/BigipInspectRest.java -->
