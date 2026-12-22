# BIG-IP Java binding

[Read-only archive drivers](../../../reference/java/archive/index.html)

[Browse tmsh commands and topics](../../../reference/java/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../src/io/github/bitwisecook/bigip/package-info.java)

The Java binding has two parts. `Adaptor`, `Endpoint`, `Archive`, `ReadSession`,
`TmshWriter`, `RuleTiming`, `Estate` and `Application` use a native library in your process.
`Client` sends requests to the bigip-control-bridge program. Put the bridge on PATH
when using `Client`. The binding needs Java 21 or newer,
because the front door uses virtual threads. To make the manual, use JDK 21
or newer. From the binding folder, run
`javadoc --snippet-path examples -d api $(find src -name '*.java')`.

```java
import io.github.bitwisecook.bigip.Client;

public class Monitor {
    public static void main(String[] args) throws Exception {
        var client = new Client("bigip-control-bridge");
        System.out.println(client.invoke(
            "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}"));
    }
}
```

## Packages

Each layer has a package with the same name. The examples and the tests are in
folders with the same names.

| Package | Contents |
|---|---|
| `io.github.bitwisecook.bigip` | `Client`, which sends requests to bigip-control-bridge |
| `io.github.bitwisecook.bigip.transport` | `Connection`, the transport to one authority. `Exchange`, `AsyncExchange`, `RestRequest` and `RestResponse`, for the HTTP client that you write, and `FixtureDevice` for tests |
| `io.github.bitwisecook.bigip.driver` | `Driver`, `RestDriver`, `TmshDriver`, `TmctlDriver`, `ArchiveDriver` with `ArchiveFormat`, and `TmuiDriver`. Also `Tmsh`, `TmshWriter` and `Declared` |
| `io.github.bitwisecook.bigip.model` | `Endpoint`, `ObjectIdentity` and `ObjectPath`, and the base of the generated classes: `BigipObject`, `TypedObject`, `Edit`, `PartsEdit`, `Access` and `Catalogue` |
| `io.github.bitwisecook.bigip.model.ltm` and one package for each other module | The generated classes of the catalogue, such as `Pool` and `PoolEdit` |
| `io.github.bitwisecook.bigip.adaptor` | The front door: `Adaptor`, `AsyncAdaptor`, `Device`, `Transaction`, `Prepared`, `Run`, `Outcome`, `View` and `Providers`. Also `ReadSession`, `Archive` and `Estate` |
| `io.github.bitwisecook.bigip.errors` | `BigipException` and its subtypes, one for each class of the taxonomy |
| `io.github.bitwisecook.bigip.application` | `Application` |
| `io.github.bitwisecook.bigip.secret` | `SecretToken`, `SecretMap`, `SecretAgent` and the resolvers |
| `io.github.bitwisecook.bigip.profile` | `RuleTiming`, `TimingSample` and `ConnectionSample` |

`Estate` is in the adaptor package, because `Estate.Reader` permits only `Archive`
and `ReadSession`. A sealed interface and the classes that it permits must be in
one package.

## Open the front door

`Adaptor.open` takes a driver, or a list of drivers in order, for each authority,
and the `Providers`. A driver takes a `Connection`. Then
`adaptor.device(authority)` gives a device, `device.load` gives a view, and
`device.transaction` gives a transaction. A commit gives a durable run and its
outcome.

```java
var https = Connection.https("bigip.example:443", "admin");
var providers = Providers.inMemory()
    .credentials((authority, account) -> Optional.of(SecretValue.of(vault.password(authority, account))))
    .secrets(resolver);
try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(https)), providers);
     var tx = adaptor.device("east-a").transaction("change-1")) {
    var device = adaptor.device("east-a");
    var pool = device.key("ltm/pool", "/Common/web");
    var view = device.load(pool);                       // records; no I/O after the load
    tx.set(pool, List.of("members", "/Common/web1:80", "ratio"), 5);
    tx.load();                                          // reads the baseline
    var preview = tx.preview();                         // no I/O
    var outcome = tx.commit();
    outcome.revert();                                   // a new transaction
}
```

- **Connections.** A `Connection` is the transport to one authority:
  `Connection.https`, `ssh`, `shellOverRest`, `asmShell`, `file`, `bytes`, `fixture`
  or `exchange`. It holds no password: at each login, a driver asks the
  `credentials` function of the `Providers`, so a rotation needs no new connection.
  `withAccount(account)` gives a copy for another account.
- **Drivers.** `RestDriver` and `TmshDriver` read and write. `ArchiveDriver` reads a
  UCS, SCF or QKView. Its `withFormat(ArchiveFormat)` refuses another format, and
  `withPassphrase(SecretToken)` names the passphrase of an encrypted UCS, which the resolver of
  the `Providers` gives for each read that needs it. `TmuiDriver` is only an option: `withTmui` of a REST or tmsh
  driver. Add `new TmctlDriver(shell)` alongside REST or tmsh to read statistics over a shell.
- **Statistics.** `device.statistics(view, "ltm/virtual")` reads against a view loaded from
  that device. `AsyncDevice.statistics` returns a `BigipFuture<String>`. Both give JSON with
  the full object keys, exact numeric values, and diagnostics for unmatched rows and refused
  fields. Unknown time or counter epoch is `null`. Use a JSON parser that keeps integer precision.
- **Records.** A `View` holds `Observation` records. A `Field` has a `FieldState` and
  an optional `Value`, which is a sealed interface. A view does no I/O, and more
  than one thread can use it.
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
- **Activation.** `activation(key, mode)` sets how the change of a WAF policy or an
  access profile that traffic uses goes into effect: `copy` stages a copy and
  switches to it, and `in-place` runs the store and the apply before the switch.
  `preview().inPlace()` lists each owner that changes in place. Another mode throws
  `InvalidException`, and another kind is the blocker `bigip.activation.kind`.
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

## Generated classes

Each module of the catalogue has a package, such as
`io.github.bitwisecook.bigip.model.ltm`. Each kind has a read class, such as `Pool`,
and each kind that the library can manage also has an edit class, such as
`PoolEdit`. `bigip-control-generate java` writes them from the compiled catalogue.
Do not edit them.

```java
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.PoolEdit;

var key = device.key(Pool.KIND, "/Common/web");
var pool = new Pool(device.load(key).get(key).orElseThrow());
pool.loadBalancingMode();                           // Optional<String>
pool.members().get("/Common/web1:80").ratio();      // OptionalLong

try (var tx = device.transaction()) {
    var edit = new PoolEdit(tx, pool.key());
    edit.setDescription("checkout");
    edit.members().get("/Common/web1:80").setRatio(5);
    edit.clearSlowRampTime();
    tx.commit();
}
```

- **Read.** A getter gives an empty `Optional` when the field is not set or is
  null. A field that the load did not read throws `NotLoadedException`, with the
  code `bigip.view.not-loaded`, so an absent value never looks empty. Parts, such
  as the members of a pool, are a `Map` by name. `Pool.allIn(view)` gives each pool
  of a view.
- **Types.** Text, links and structures are `String`, an integer is `OptionalLong`,
  a flag is `Optional<Boolean>`, an address or an endpoint is `Optional<Endpoint>`,
  and a list of links is `Optional<List<String>>`.
- **Edit.** A setter sets a field in the transaction, sync or async, and a `clear`
  method gives it back its default. A setter refuses null. A field that the device
  sets has no setter. An edit holds only changes, so it has no getters.
- **Select by kind.** Each read class implements `BigipObject`. A `switch` with
  `case Pool p` selects a kind, and must have a default case, because kinds are
  open. Two objects with the same class and key are equal.
- **Catalogue.** `Catalogue.DIGEST` is the digest of the catalogue, and
  `Catalogue.CLASSES` names the read class of each kind without loading it.

The test `bindings/java/test/model/KindsTest.java` shows each call.

## Old names

These names stay for one minor version, and the compiler gives a warning.

| Old name | New name |
|---|---|
| `ReadSession.openSsh`, `openRest` and `openTmshOverRest`, with checked exceptions | `Adaptor.open` with a driver for each authority, and the unchecked `BigipException` |

## API reference

- [Typed endpoints and runnable example](../../../java-api/io/github/bitwisecook/bigip/model/Endpoint.html#parse(java.lang.String))
- [Client](client.md)
- [Client constructor](client.md#client)
- [Client.invoke](client.md#invoke)

[Operations and error codes](../../protocol/docs/README.md)

## Read a topology snapshot

Open an SCF, UCS or QKView file with `Archive.open` in a try-with-resources
statement. The native library reads the archive and returns Java strings,
unsigned numbers, lists and named fields. An observation stays valid after the
archive closes.

The [Java archive
reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/Archive.html) contains
the example and the command to run it.

## Read managed objects over SSH

`ReadSession.openSsh` makes a read-only tmsh session. Use `observe` to read
fields. Examine the state of the observation before you use its value and
revision.

The [Java SSH
reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/ReadSession.html#openSsh(java.lang.String,java.lang.String,java.lang.String,java.nio.file.Path,int))
contains a complete program. The program reads a virtual server and follows its
iRules, pool members and TCP monitors.

## Inspect iControl REST routes

Use `ReadSession.openRest` and `inspect` with GET, HEAD or OPTIONS. The response
contains the HTTP status, all the headers and the original bytes of the body. It
stays valid after the session closes.

The [Java REST
reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/ReadSession.html#openRest(java.lang.String,java.lang.String,java.lang.String,int))
contains an example for the virtual server collection and one virtual server.

## Preview a REST request target

Use `ReadSession.restRequestTarget` with path components and a query map that
have no URL encoding. It does not connect to a device. The [Java route preview
reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/ReadSession.html#restRequestTarget(java.lang.String,java.util.List,java.util.Map))
contains an example.

## Decode a saved timing response

Put the jar on the class path and its JNI library on `java.library.path`. Give
the example the full path of the iRule and the saved stats file. Each counter is
an `Optional<BigInteger>`, which is empty if the reply does not contain the
counter.

<!-- example: source bindings/java/examples/profile/BigipRuleTiming.java -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put the SDK jar on the
class path and its JNI library on `java.library.path`. Give the example the full
path of an iRule that has timing enabled. The sample contains the identity of
the device and the counters. It stays valid after the session closes.

<!-- example: source bindings/java/examples/profile/BigipSampleTiming.java -->

[Java sampling reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/ReadSession.html#sampleRuleTiming(java.lang.String))

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put the SDK jar on the
class path and its JNI library on `java.library.path`. Give the example a
listener port. An address is an `InetAddress`. A counter is a `BigInteger`,
because a `long` has a sign.

<!-- example: source bindings/java/examples/profile/BigipSampleConnections.java -->

[Java sampling reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/ReadSession.html#sampleConnections(int))

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put the SDK jar on the
class path and its JNI library on `java.library.path`. Give the example the path of
an application, such as `/Common/shop`.

`Declared.plan` opens no connection. The properties of an object are JSON text.
Draft changes with `Device.declaredWorkload` and a durable journal.
Load the baseline and review the preview before committing.

`Declared.compare` compares a declaration with a saved response. `Declared.rehearse`
runs a plan on a device in memory. A `Declared.DeclarationException` has the reason,
and a `Declared.ApplyException` has the outcome.

<!-- example: source bindings/java/examples/driver/BigipDeclared.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/driver/Declared.html) · [Rules and limits](../../protocol/docs/declared.md)

## Use secrets

Supply a durable journal and a resolver with `Providers.journal(journal).secrets(resolver)`.
Add the write to a transaction using `Transaction.secret` and explicitly call
`acceptIrreversible` before applying the checked plan. The resolver gets the value
immediately before the write. The example verifies that the device stored a sealed
password for the monitor.

Put the SDK jar on the class path and its JNI library on `java.library.path`. Compile
`BigipDriver.java` alongside `BigipWriteSecret.java`. Set `BIGIP_HOST`, `BIGIP_USERNAME`,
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
record VaultSecretResolver(VaultVersionedKeyValueOperations vault) implements SecretResolver {
    public Optional<SecretValue> resolve(SecretLookup lookup) {
        var parts = lookup.location().split("#", 2);
        var version = lookup.version().map(Integer::valueOf).map(Version::from).orElse(Version.unversioned());
        return Optional.ofNullable(vault.get(parts[0], version))
            .map(Versioned::getData)
            .map(fields -> (String) fields.get(parts[1]))
            .map(SecretValue::of);
    }
}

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
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Put the SDK jar on the class path and its JNI library on `java.library.path`. Then run
`BigipTmshChange /Common/web "Web service"`.

<!-- example: source bindings/java/examples/driver/BigipTmshChange.java -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- A `ReadSession` can only read, so `TmshWriter` opens a connection of its own. Close it, or
  use it in a `try` statement.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- An `Argument.Block` is a list or a group of settings. An `Argument.Secret` is the place for
  a secret. Give `withSecrets` the resolver. Only SSH accepts a secret.
- A `ChangeException` has the `delivery`, which tells how far the change came.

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

For reads, pass the exchange to `ReadSession.open`. For checked transactions, pass
the exchange to `Connection.exchange` and the connection to a `RestDriver`. Supply
the resolver with `Providers.secrets` when opening the adaptor.

- Send each request one time, with a time limit, and do not follow a redirect.
- If `send` throws an exception, the session reports that the result is not known. The
  exception is the cause, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the array of the body when `send` returns.
- The legacy operations of an estate that change a device need the
  connection settings of the library, and do not accept your exchange.

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/transport/Exchange.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. With the jar and the
native library in `packages`, run the example with the full path of a pool:

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
  -cp packages/bigip-control-0.1.0.jar BigipPoolMembers.java /Tenant/Apps/backend
```

`ReadSession.poolMembers` returns the members. Each member has a name and an
optional endpoint. The endpoint has an `InetAddress` if the address is not a DNS
name. An empty list means that the driver confirmed that the pool has no
members.

Use `--with-monitor` to call `ReadSession.poolConfiguration`. It reads the
members, the monitor policy and the revision together. If the pool changes while
the driver reads the pages, the method fails.

<!-- example: source bindings/java/examples/adaptor/BigipPoolMembers.java -->

[Java API reference](../../../java-api/io/github/bitwisecook/bigip/adaptor/ReadSession.html#poolMembers(java.lang.String))

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. The example reads the
interval, the timeout and the revision together. The two times are in seconds.
The REST and tmsh drivers read TCP monitors only.

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages -cp packages/bigip-control-0.1.0.jar BigipMonitorTiming.java /Common/tcp-check
```

<!-- example: source bindings/java/examples/adaptor/BigipMonitorTiming.java -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Save the example below
in the SDK folder, then run it:

```sh
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages -cp packages/bigip-control-0.1.0.jar BigipVirtualConfiguration.java /Common/frontend
```

The result contains the listener, the optional path of the pool and the paths of
the iRules, with one revision. If the driver does not establish all the fields,
the method fails.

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
