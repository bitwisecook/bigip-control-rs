# Node.js binding for JavaScript and TypeScript

[Read-only archive drivers](../../reference/javascript/archive/index.html)

[Browse tmsh commands and topics](../../reference/javascript/tmsh/index.html).

[API and driver coverage](../coverage.md)

`bigip-control` is one package for the two languages. Each code block of this manual is
JavaScript. It is also valid TypeScript in strict mode, except that the last one, a class,
needs types for its parameters.
Each program in the [examples](examples) has a JavaScript file (`.mjs`) and a TypeScript
file (`.mts`). The [TypeScript guide](typescript.md) has the TypeScript files, and tells
what the compiler finds for you.

Use a supported version of Node.js: 22 from 22.12, 24, or 26 from 26.15.1. Earlier
releases of 26 have
[CVE-2026-143945](https://nodejs.org/en/blog/vulnerability/december-2026-json-parse-vulnerability),
a fault in `JSON.parse` that can run code from a malformed document. The binding
refuses to load its native module on them.

From the repository root, build the native module and compile the TypeScript source. Each
example in this manual uses both:

```sh
cargo build --locked -p bigip-control-c
python3 tools/node_binding.py "${CARGO_TARGET_DIR:-target}/debug/libbigip_control_c.a"
```

The package has ES modules. `import` works in each version, and `require("bigip-control")`
works too.

## Start here

This program reads an archive. It goes from a virtual server to the certificates of its
client SSL profiles, and then to their keys:

```js
import { Adaptor, ArchiveDriver, Connection } from "bigip-control";
import * as ltm from "bigip-control/model/ltm";

// Open an archive as a device. For a live device, only this step is different.
const driver = new ArchiveDriver(Connection.file("backup.ucs"), { format: "ucs" });
const adaptor = await Adaptor.open({ backup: driver });

// Load the virtual servers and the objects on the path. Only this step reads.
const view = await adaptor.device("backup").load({
  kind: "ltm/virtual",
  follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"],
});

// Go from object to object with properties. A null link is one that is not set.
const server = view.all(ltm.Virtual).get("/Shop/checkout");
for (const profile of server?.profiles.of(ltm.ProfileClientSsl) ?? []) {
  for (const { cert, key } of profile.certKeyChain.values()) {
    if (cert && key) console.log(cert.name, cert.serialNumber, cert.notAfter, cert.matches(key));
  }
}

// Close the adaptor, so that the library releases the archive.
await adaptor.close();
```

The full program is in [Go from a virtual server to its certificate](#go-from-a-virtual-server-to-its-certificate).

Each refusal of the library is a `BigipError`: see [errors](#errors). For browsers, see
the [Wasm guide](../wasm/README.md). A tool that speaks the
[binding protocol](../README.md#requests-and-responses) imports
[`bigip-control/protocol`](docs/javascript/protocol.md).

## Getting Started

[Run the offline exercises](docs/getting-started.md) to read a saved listener and
its TLS association, check and restore a pool member, and rehearse checkout
publication and rollback. See the same guide for the
[remaining connected HTTPS and HA/GTM evidence](docs/getting-started.md#evidence-for-the-connected-workflows).

## Typed classes for each kind

Each module of the catalogue, such as `ltm`, `net` or `sys`, has a subpath:
`bigip-control/model/ltm`. A name with more than one word is in camel case,
such as `bigip-control/model/apiProtection`. Each kind has a class to read it. Each kind
that the library can manage also has an edit class.

### Read an object

```js
import { Pool } from "bigip-control/model/ltm";

// Load one pool with its members and its monitors.
const key = Pool.keyOf(device, "/Common/checkout");
const view = await device.load({ keys: [key], follow: ["monitor"] });

// Get the pool from the view. The result is undefined if the device does not have it.
const pool = view.get(Pool, key);
if (!pool) throw new Error("the device does not have the pool");

// Read a value as a property.
console.log(pool.name, pool.loadBalancingMode);

// The members are parts of the pool, in a Map by name.
for (const [name, member] of pool.members) console.log(name, member.ratio, member.address);

// The rule of the monitors has a mode, and a link to each monitor.
console.log(pool.monitor?.policy.mode, pool.monitor?.monitors.names);
```

| The field in the catalogue | The property in JavaScript |
|---|---|
| Text, or one of a set of words | `string`. TypeScript knows the words. |
| An integer | `number`. A value above 2⁵³ − 1 throws an `InvalidRangeError`, so no digit is lost. |
| A switch or a flag | `boolean` |
| A time | `Date` |
| An address with a port | `Endpoint` |
| The destination of a monitor, such as `*:80` | `ProbeTarget` |
| A link to one object | That object, such as `server.defaultPool`. `server.defaultPoolName` has its full path. |
| A link to many objects | `Links`: iterate over it, or use `names`, `of(Class)` and `settled()` |
| A monitor rule | `MonitorRule` with `monitors` and `policy` |
| Parts, such as the members of a pool | A read-only `Map` by name |
| One nested block, such as `profile.explicitProxy` | An object with its own properties, or `null` |
| Many nested blocks | An array in the order of the device, or a read-only `Map` if the blocks have names |
| Anything else | `string`, as BIG-IP shows it |

- **`null` has one meaning:** the field or the link is not set on the device.
- **A value that nobody read is an error.** If the driver cannot give a field, its property
  throws an `UnsupportedError`. If the load did not read the object, it throws a
  `NotLoadedError`. The message names the object, the field and the source.
- A property takes the name of the catalogue in camel case. A field with the name of a
  member, such as `name`, gets the suffix `Value`.
- An object also has `kind`, `ref` (its key), `parent`, `usedBy` and `observation`, which has
  the state and the source of each field.
- The same object of a view is always the same object in JavaScript, so `===` works.
- `console.log` and `JSON.stringify` show each field that has a value. A secret field shows
  only `<encrypted>` or `<clear>`.
- An object is frozen. An assignment throws a `TypeError`.

### Follow the links

```js
// A link to one object is that object, or null.
console.log(server.defaultPool?.monitor?.monitors.names);

// A list of links can have objects of more than one kind. Select one kind with its class.
for (const tcp of server.profiles.of(ltm.ProfileTcp)) console.log(tcp.name, tcp.idleTimeout);

// Get each result, also if one link leads to no object. The form is that of Promise.allSettled.
for (const result of server.rules.settled()) {
  if (result.status === "rejected") console.log(result.reason.message);
}

// A link can have its own settings. Here, the context tells which side of the connection uses the profile.
console.log(server.links.profiles.get("/Common/clientssl")?.context);

// Go back: find each object of the view that uses this certificate.
for (const { object, field, owner } of certificate.usedBy) console.log(owner.name, object.name, field);
```

- A load reads the links that `follow` names. The names are those of the catalogue, with a
  dot between two steps, such as `default-pool.monitor`. A load that follows a link lists all
  objects of the kind that the link leads to.
- `certificate.matches(key)` compares the two public keys. It gives `true` or `false`, and it
  throws if a source does not give one of the public keys. For example, a key with a
  passphrase in an archive does not show it.
- `usedBy.complete` is true if the load read every kind that can use the object. If it is
  false, there can be more users.

### Read a nested block

Some fields hold a block with fields of its own. Each block has a class, such as
`ProfileHttpExplicitProxy`:

```js
import { ProfileHttp } from "bigip-control/model/ltm";

// Load an HTTP profile, and the DNS resolver that its explicit proxy uses.
const view = await device.load({ kind: "ltm/profile/http", follow: ["explicit-proxy.dns-resolver"] });
const profile = view.get(ProfileHttp, "/Common/proxy");

// The block is an object with typed properties.
const proxy = profile?.explicitProxy;
console.log(proxy?.enabled, proxy?.hostNames);

// A link in a block leads to its object. The forward zones of the resolver are blocks by name.
for (const [name, zone] of proxy?.dnsResolver?.forwardZones ?? []) {
  console.log(name, [...zone.nameservers.keys()]);
}
```

- The `parent` of a block is the object that has it. The `usedBy` of a link target names the
  field with its path, such as `explicit-proxy.tunnel-name`.
- If a file leaves out a block, the object of the block is there, and each of its properties throws an
  `UnsupportedError`. Only the device knows the values.
- A block is only for reading. `profile.fieldState("explicit-proxy")` gives the text of the source,
  and `profile.observation.blocks` gives the facts without types.

### Read a database variable in its type

A database variable is text on the device. The device also gives the range of each variable, so
the library can give the value its own type:

```js
import { OutsideRange } from "bigip-control/model";
import { Db } from "bigip-control/model/sys";

// Load each database variable, and get one by its name.
const variables = await device.load({ kind: "sys/db" });
const variable = variables.get(Db, "ui.advisory.enabled");

// The value is text. The typed value of this variable is true or false.
console.log(variable?.value, variable?.typedValue, variable?.typedDefault);

// The range tells which values the device permits.
if (variable?.permits.type === "words") console.log(variable.permits.words);

// The device can have a value that its range does not permit.
if (variable?.typedValue instanceof OutsideRange) console.log(variable.typedValue.text);
```

A whole number is a `number`, or a `bigint` if a `number` cannot hold it exactly. An address is an
`Endpoint` without a port. No value is `null`. A secret throws, and so does a source that has no
ranges, such as an SCF.

### Change an object

```js
import { Pool, PoolEdit } from "bigip-control/model/ltm";

// Start a transaction. The request ID lets a new process find this change after a crash.
const tx = device.transaction({ requestId: "change-1" });

// Name the fields that change. The other fields stay as they are.
const key = Pool.keyOf(device, "/Common/checkout");
const pool = new PoolEdit(tx, key);
pool.set({ description: "Checkout service", loadBalancingMode: "ratio-member" });
pool.clear("slowRampTime");

// Change one member, add one, and delete one.
pool.members.get("/Common/web1:80").set({ ratio: 5 });
pool.members.add("/Common/web4:80", { ratio: 1 });
pool.members.delete("/Common/web2:80");

// Create an object with its parts.
PoolEdit.add(tx, Pool.keyOf(device, "/Common/spare"), { members: { "/Common/web9:80": { ratio: 1 } } });

// Read the device, and look at the change. Nothing is written before the commit.
await tx.load();
console.log(tx.preview().changes);
await tx.commit();
```

- An edit holds only changes. To know the value of today, read the object from the view.
- `set` refuses a field that the kind does not have, a field that only the device sets,
  and `null`. The error is an `InvalidError` with the code `bigip.call.argument`. To give a field its default value, use `clear`.
- A link takes the key of its target, an object, or a full path.
- A secret takes a `SecretToken`, and never text.
- The classes work with the main entry and with `bigip-control/sync`.
- The first import of a module builds its classes, and does not load the native module.
  `bigip-control-generate js bindings/js/model` writes the modules and
  their types.

## Read an AS3, FAST or DO document

Each engine has a module in `bigip-control/document`:

| Module | Documents |
|---|---|
| `as3` | Declarations of AS3 |
| `do` | Documents of Declarative Onboarding |
| `fast` | Requests of FAST, with the parameters of the templates of F5 |
| `iapps` | Classic iApps: the service with its parameters |
| `iappsLx` | Blocks of iApps LX |
| `declarativeApi` | Applications of the Declarative API. `object` of a resource is its native object, such as an `ltm.Pool`. |

Each class of the engine is a class of the module, and each property has its type. No I/O.

```js
import { readFileSync } from "node:fs";
import { DeviceLink } from "bigip-control/document";
import * as as3 from "bigip-control/document/as3";

// Read the declaration, as text or as a parsed value.
const declaration = as3.parse(readFileSync("declaration.json", "utf8"));

// Look at what does not follow the types.
for (const { level, text } of declaration.findings) console.log(level, text);

// Find each object of one class, in all tenants and applications.
for (const service of declaration.all(as3.ServiceHttps)) {
  // Follow a link to an object of the declaration, or to an object of the device.
  const { pool } = service;
  if (pool instanceof as3.Pool) console.log(pool.node.path, pool.members?.length);
  if (pool instanceof DeviceLink) console.log("on the device:", pool.path);
}
```

| In the document | The property in JavaScript |
|---|---|
| A block | An object of its class. A word such as `monitorType` selects the class: `MonitorHttp` extends `Monitor`. |
| A link | The object of the document, a `DeviceLink`, or a word such as `none` |
| Text, a number or a flag | `string`, `number` or `boolean`. DO also takes text for a number or a flag, and a pointer to another value. The property gives the value itself. |
| A time | `Date` |
| A list, and a map | A frozen array, and a read-only `Map` |
| Objects with free names | `objects`, such as `tenant.objects.get("web")` or `tenant.objects.of(as3.Application)` |
| Values with free names | `entries` |

- A property has the same name as in the document.
- **A property that is not there gives its default, or `null`.** `object.node.has("label")` tells
  if the document gives it.
- **A read of a value of a wrong type throws** an `InvalidError`, and a read of a link to nothing
  throws a `NotFoundError`. The parse itself throws only if the text is not JSON.
- `node` has the place of an object: `path`, `name`, `parent`, `json` and `usedBy`, which has each
  link to the object.
- `link.find(view)` gives the object of a `DeviceLink` in a view that you loaded, as a class of the
  model. If the load did not read it, this throws a `NotLoadedError`.
- A `DeviceLink` has the `path` of the object. If the document gives a REST address, `address`
  has it too.
- `parse(document, Class)` reads one object that is not in a whole document, such as
  `as3.parse(json, as3.Pool)` or a reply: `fast.parse(json, fast.Task)`.
- `resource.object` of a Declarative API document has the types and the links of
  `bigip-control/model`, and `application.view` has all of them, for `view.all(ltm.Virtual)`.
  This needs no device. A property that the document does not give is an `UnsupportedError`,
  because only the device knows its default. A short name of an object outside the document is
  an `InvalidError`: only the device can tell which object it finds. `resource.properties` has
  the JSON.
- `block.object` of a Declarative Onboarding document, such as `vlan.object`, is the native object
  that the block sets, and `document.root.view` has all of them. A block that can set more than
  one object has each of them in `nativeObjects`. An error is the answer for an object of the
  device itself, such as the one of `ConfigSync`, because the document does not name the device.
- An object with a class that the types do not have is an `UnknownObject`. Its `node.json` has the
  properties.
- A document cannot change. Edit a copy of the JSON and parse it again. The new `findings` check
  the edit.
- `console.log` and the errors show no secret. `JSON.stringify` gives the complete document with
  its secrets, because a program sends it.
- If the block of a link has a property beside the path, the class has it too. An example is
  `tagDataGroupIsExternal`.
- `bigip-control-generate js-documents bindings/js/document` writes the modules and their types.

## Open an adaptor

The front door is `Adaptor.open`. Open an adaptor, get a device, load a view and
change it in a transaction:

```js
import { Adaptor, Connection, RestDriver } from "bigip-control";
import { Pool, PoolEdit } from "bigip-control/model/ltm";

// Tell the library where the device is, and how to get the password. The adaptor does not connect now.
const https = Connection.https("bigip.example:443", "admin");
const adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, {
  credentials: (authority, account) => vault.password(authority, account),
  secrets: resolver,
});
try {
  // Read one pool. This is the first step that uses the device.
  const device = adaptor.device("east-a");
  const key = Pool.keyOf(device, "/Common/web");
  const pool = (await device.load({ keys: [key] })).get(Pool, key);
  console.log(pool?.members.get("/Common/web1:80")?.ratio);

  // Prepare a change, and show it.
  const tx = device.transaction({ requestId: "change-1" });
  new PoolEdit(tx, key).members.get("/Common/web1:80").set({ ratio: 5 });
  await tx.load();
  console.log(tx.preview().changes);

  // Wait up to 30 seconds. The run can continue if admission happened before the abort.
  const outcome = await tx.commit({ signal: AbortSignal.timeout(30_000) });
  console.log(outcome.state, tx.run?.id);
} finally {
  await adaptor.close();
}
```

- A program that learns the kind or the field at run time can use names:
  `tx.set(device.key("ltm/pool", path), ["members", "/Common/web1:80", "ratio"], 5)`, and
  `view.observation(key).field("ratio")`. `key.part("ltm/pool/members", "/Common/web1:80")` gives the
  key of a part, for `tx.add` and `tx.delete`. `key.parent` is the key of its object.
- Each call that does I/O gives a Promise, and takes `{ signal }`. An abort
  stops the wait, and the Promise rejects with `signal.reason`. An abort
  before admission ends the request with no recorded run or native write.
  Qualification might already have read the device. After admission,
  `tx.run` gives the run and `run.outcome()` waits for its outcome. See
  [the cancellation fixture](docs/javascript/checked-execution.md#stop-a-wait-at-the-admission-boundary)
  and [Continue after a crash](#continue-after-a-crash).
- A call refuses an option that it does not have, with an `InvalidError` and
  the code `bigip.call.option`. Thus a misspelt `requestID` is an error, and
  the library does not make a random ID.
- `adaptor.device`, `device.key`, `device.transaction`, each edit,
  `tx.preview()` and `tx.check()` do no I/O.
- `tx.preview().irreversible` lists each step that has no inverse, such as a
  secret write with no record of the old secret. `tx.commit()` refuses it with
  `bigip.qualify.irreversible` until `tx.acceptIrreversible()`.
  `tx.forbidIrreversible()` refuses it also after an accept, with
  `bigip.call.irreversible`. `outcome.acceptIrreversible()` and
  `outcome.forbidIrreversible()` do the same for `outcome.revert()`.
- A `Connection` is the transport to one authority: `Connection.https`,
  `ssh`, `shellOverRest`, `asmShell`, `file`, `bytes`, `fixture` or
  `exchange`. It holds no password: at each login, a driver asks the
  `credentials` function of the options. A driver takes a connection:
  `RestDriver`, `TmshDriver` or `ArchiveDriver`. `TmuiDriver` is only the
  `tmui` option of a REST or tmsh driver.
- The certificate of a device must come from a public certificate authority.
  The option `caFile` or `caPem` of `Connection.https` gives your own
  authorities, such as that of your company, as a PEM file or PEM text. Then
  only those are trusted. The first call fails with the code
  `bigip.transport.certificate` if the certificate is not from them, or does
  not have the name or the address that you connect to in its subject
  alternative name. The certificate that a new BIG-IP makes for itself normally
  does not have it, so give the device its own certificate first.
- A list, such as `[new TmshDriver(ssh), new RestDriver(https)]`, reaches
  one device through more than one driver, in this order. A list takes REST
  and tmsh drivers only: else `Adaptor.open` rejects with
  `bigip.adaptor.drivers`. A read uses the next driver only when the one before it did
  not send. A write goes through the first driver that carries the whole
  change. When no driver carries it alone, it runs as ordered groups, each in
  its own native transaction, and `tx.preview().groups` lists them as
  `{ driver, keys }`. `tx.commit()` refuses groups with `bigip.plan.ordered`
  until `tx.acceptOrdered()`. `outcome.acceptOrdered()` does the same for
  `outcome.revert()`.
- When two drivers give a field differently, the view keeps the value of the
  first driver. `observed.sourceOf(name)` gives the driver of a field, and
  `observed.sources` gives each field that another driver gave.
  `observed.differences` gives the value of each other driver, and
  `view.differences()` lists each difference as
  `{ key, field, kept, source, others }`.
- `tx.activation(key, "in-place")` changes a WAF policy or an access profile
  that traffic uses before the switch, with no copy, and
  `tx.preview().inPlace` lists it as `{ target, reason }`. `"copy"` stages a
  copy and switches to it. Another mode throws an `InvalidError`.
- After a change by copy, traffic uses the copy and not the original. Call `tx.followCopies()`
  before the load, and an edit of the original changes its present copy. The preview names both
  in the warning `bigip.copy.followed`. `device.presentCopy(key)` gives the copy as
  `{ key, version }`, or `null` if traffic uses the original.
- `tx.preview().warnings` lists what the plan cannot check and the program
  should, each as `{ code, target, reason }`. A warning blocks nothing.
- `device.adopt(keys, { owner, actor, approval, managed, expected })` records
  a `Claim` of each existing object in the journal. It writes nothing to the
  device. `managed` limits the claim to these fields. `expected`, a view of the
  review, gives a `StaleError` with `bigip.adopt.changed` when an object
  changed. `device.claims(keys)` reads the claims, and
  `device.relinquish(keys, { owner, actor, approval })` ends them. Both use
  only the journal, which can be on a disk, so each gives a Promise. In the sync
  entry they wait, and take no `timeout`.
- `device.transaction({ owner })` changes objects for that owner. A claim of
  another owner is the blocker `bigip.ownership.other`, and a commit rejects
  with a `ConflictError`. A transaction with no owner changes only unclaimed
  objects.
- A view never changes. In `view.observation(key).field(name)`, a field has a `state`: `known`,
  `null`, `unset`, `unread` or `opaque`. Only a known field has a `value`. A value has a
  `type`, and there an integer is a `bigint`. The [typed classes](#typed-classes-for-each-kind)
  give the values as properties, with an integer as a `number`.
- `console.log(view)` shows each object with its fields that are set.
  `JSON.stringify(view)` gives every field, with each `bigint` as text. A
  secret field shows only `<encrypted>` or `<clear>`, never its value. The
  text of an iRule or of a monitor string is not a secret field, so do not log
  a view that can have a secret there.
- `await device.statistics(view, "ltm/virtual", { signal })` reads against an existing view of
  that device. It returns samples by object key, along with `unjoined` rows and `refused` fields.
  Integer values are `bigint`, and `time` is a `Date`. Unknown time or epoch is `null`.
  Add `new TmctlDriver(shell)` alongside a REST or tmsh configuration driver to put tmctl in
  the statistics driver order. The sync entry uses the same method with `{ timeout }`.
- `Connection.exchange` takes your HTTP client: an `Exchange`, an object with
  `send(request)` and `verifiesTls`, or a function. `send`, a resolver and a
  credentials function can be sync or `async`. They run on the event loop, and the event loop does not
  stop while the library waits. If one of them throws, its error is the `cause` of the error of the call, also
  when other calls run at the same time. It can repeat a secret, so do not log it. The message does not have its text.
- `new ArchiveDriver(Connection.bytes(name, bytes), { format, passphrase })` reads an archive.
  Without a `format` it infers one. The `passphrase` is the `SecretToken` of an encrypted UCS, and
  the resolver in `secrets` gives its value when the first read opens the file.
  `new TmshDriver(Connection.fixture(fixture))` reaches a `FixtureDevice`
  through tmsh, for tests.
- `await using adaptor = await Adaptor.open(…)` closes an adaptor or a transaction at the end
  of its block. TypeScript and Node.js from 24 have this syntax. JavaScript on Node.js 22
  does not, so the examples use `close()`. A close before a submit discards the draft.

### Continue after a crash

A program can stop after it sent a change and before it got the answer. Make
the same transaction again, with the same `requestId` and a durable journal,
and ask for its run before `load`:

```js
// Open the device with a journal on a disk. The journal keeps each change that the program sent.
const settings = { journal: "/var/lib/bigip", credentials: password };
const adaptor = await Adaptor.open({ "east-a": new RestDriver(https) }, settings);
const device = adaptor.device("east-a");

// Make the same transaction again, with the same request ID.
const tx = device.transaction({ requestId: "change-1" });
new PoolEdit(tx, Pool.keyOf(device, "/Common/web")).members.get("/Common/web1:80").set({ ratio: 5 });

// Find the earlier run. It is null at the first start, and then the program sends the change.
const earlier = await tx.findRun();
const outcome = earlier ? await earlier.outcome() : await tx.commit();
```

- `tx.findRun()` reads only the journal. It compares the device, the owner and
  the edits, and rejects with a `ConflictError` and `bigip.request.reused` if
  the ID was used for another change.
- A found run is also `tx.run`. A commit then gives the outcome of that run,
  and sends no second change.
- `earlier.outcome()` rejects with the error of the run if it did not commit.
  That answer does not change. Correct the cause, then use a new ID.
- An outcome always means that the device has the values. `outcome.state` is
  `"committed"`, or `"satisfied"` if no evidence shows that this run made them.
  `outcome.committed` is then false, which is not a failure, and `revert()`
  rejects with `bigip.revert.not-owned`. After a crash, a declaration of the
  Declarative API ends as `satisfied`, because the device does not record who
  sent it.
- A run can stay in doubt: `earlier.outcome()` then rejects with an
  `InDoubtError` each time. This can occur if the answer to a change of an iApp
  service or an iApps LX block was lost. Each change of that device through the
  same journal is then refused with `bigip.lock.held`, until a person
  [ends the run](#end-a-run-in-doubt).
  `(await run.status()).cause` gives the same error without a throw.
- `adaptor.runForRequest(id)` is for a tool that has only the ID. It gives the
  run or null, and compares nothing.

### End a run in doubt

BIG-IP does not show who made an iApp service or an iApps LX block. If the
answer to such a change was lost, no later read settles the run. A person reads
what the device has, and decides:

```js
// Find the run, and read what the device has now. This changes nothing.
const run = await adaptor.runForRequest("create-shop");
if (!run) throw new Error("the journal has no such run");
const review = await run.review();
console.log(review.target.name, review.present, review.closeAfter);

// A person looks at the device, and waits until review.closeAfter. Then end the run, with the reason.
const status = await run.close(review, { actor: "engineer", reason: "the service is there" });

// The state stays "in-doubt", because the result of the change is still not known.
console.log(status.state, status.closed?.at);
```

- `close` changes nothing on the device. It reads the device again, and rejects
  with `bigip.preview.changed` if it shows something else than the review.
- Before `closeAfter`, the device can still work on the request, and `close`
  rejects with `bigip.lock.held`. For an iApp service, the time comes from the limit
  `max-script-run-time` of `sys scriptd` on the device, so the account must be
  able to read it.
- The run no longer holds the device, and is never sent again. `outcome()` still
  rejects with an `InDoubtError`.
- An object that the run made has no owner. Use `device.adopt` before you change
  or retire it. For an iApps LX block, `review.present` has each block with the
  same name and template, and another program can have made one of them.
- To close from another process, keep `review.digest` and give `{ digest }`.
- Any other run is refused with `bigip.run.not-closable`. Call its `outcome()`.

### Set up a device

`device.baseline` has the setup of a device. A read gives a report. In a
report, null means that the device gave no evidence, and it is not false:

```js
// Make sure that the device can take configuration. After a start, this can need some minutes.
const { baseline } = device;
const readiness = await baseline.readiness();
if (!readiness.configurationReady) throw new Error(`not ready: ${readiness.mcpPhase}`);

// Draft new DNS servers for the management plane, and read the settings of today.
const draft = baseline.setNetwork({ requestId: "dns-1", service: "dns", nameServers: ["192.0.2.53"] });
await draft.load();

// Review the steps that the library cannot revert. Accept them, and then commit.
console.log(draft.preview().irreversible);
draft.acceptIrreversible();
await draft.commit();
```

| Read | Report |
|---|---|
| `readiness()` | The MCP phase, and whether the device can take configuration |
| `license()` | The version and the dates of the licence |
| `firstContact(token)` | Whether a password is `active`, `expired` or `unconfirmed` |
| `network("dns")` and `network("ntp")` | The management lists. It needs tmsh. |
| `software()` | The images and the boot volumes. It needs tmsh. |
| `onboardingExtension()` | The version of Declarative Onboarding, and the schemas that it takes |
| `onboardingPreview(document)` | What a deployment of the document would change |
| `onboardingChanges(document)` | The values of now and after for each native field that the document sets |
| `onboardingTask(id)` | Whether a task is `running`, `succeeded`, `failed` or `unknown` |

| Method | Draft |
|---|---|
| `replacePassword({ current, replacement, requestId })` | A new password in place of an expired one, from two tokens with versions |
| `provision({ module, level, requestId })` | The level of a module |
| `setNetwork({ service, …, requestId })` | `nameServers` and `search` of `dns`, or `servers` of `ntp` |
| `onboard({ reviewed, document, requestId })` | Declarative Onboarding: the reviewed text, and the token of the same document |
| `installPackage`, `upgradePackage` and `uninstallPackage` | An extension package. An install and an upgrade need the `sha256` of the staged RPM. |
| `installSoftware({ image, sha256, volume, requestId })` | A staged image on a volume that is not active |

- These changes need `{ journal: directory }`. A change can end the
  session that sent it, and the program then finds the run in the journal with
  [`findRun`](#continue-after-a-crash).
- A list that `setNetwork` does not get stays as it is.

### Preview Declarative Onboarding

Declarative Onboarding also changes what the document does not name. If the
document names one VLAN, the extension removes the other VLANs of `/Common`.
Read the preview before you deploy:

```js
// Read the JSON text that you want to deploy.
const document = await readFile("onboarding.json", "utf8");

// Make sure that the device has the extension. Without it, this read rejects with a NotFoundError.
const { baseline } = device;
const extension = await baseline.onboardingExtension();
console.log(`Declarative Onboarding ${extension.version}`);

// Ask what the document would change. This read changes nothing.
const preview = await baseline.onboardingPreview(document);

// Show each change outside the document, for example "remove VLAN /Common/old".
for (const effect of preview.sideEffects) console.log(effect.text);
if (!preview.sideEffectsKnown) console.log("Other changes are possible.");

// Correct the document if the device does not have one of its database variables.
if (preview.unknownVariables.length > 0) throw new Error(`unknown: ${preview.unknownVariables.join(", ")}`);

// Compare each native field that the document sets with the value on the device. This read changes nothing.
const { fields, unmapped } = await baseline.onboardingChanges(document);
for (const { key, field, effect, now, after } of fields) {
  // The effect of a secret is "secret", and its two values are always null.
  if (effect === "change") console.log(`${key} ${field}: ${now} becomes ${after}`);
}

// Show each property that the library cannot compare, such as one of a licence.
for (const { path } of unmapped) console.log(`not compared: ${path}`);
```

- `onboardingChanges` has only what the document names, and the preview has the
  changes outside the document. Read both.
- `effect` is `same`, `change`, `create`, `extra`, `secret` or `unclear`.
  `extra` is an entry of a list that only the device has. `unclear` has a
  `reason`, because the library does not guess.
- The preview has the names of entries and properties, and never a value. The
  name of an SNMP community is a secret, so the preview hides it.
- The preview is not complete. An empty `sideEffects` does not prove that
  nothing else changes.
- `previous` is the last document that the extension deployed, and `observed`
  is what it reads now. If the extension refuses to read the device, `observed`
  has the state `refused` with the reasons.
- `onboardingTask` takes the ID that the extension gave to a program that sent
  a document. For a change from `onboard`, use the outcome of its run.

### Deploy a workload

`device.workloads` has the applications of a device. Each method that changes
the device gives a `Draft`: the steps of a transaction, without the edits. It
does no I/O until `load`, and its `requestId` is necessary.

```js
import { defineWorkload } from "bigip-control";

// Describe the application. Each component has a role, and not a device.
const shop = defineWorkload({
  version: 1, application: "shop", owner: "payments",
  components: {
    service: { kind: "ltm/pool", role: "edge", name: "/Common/shop", spec: { "load-balancing-mode": "ratio-member" } },
  },
});

// Select the device of each role, and draft the change.
const placement = { edge: "east-a" };
const draft = device.workloads.native(shop, { placement, requestId: "change-2" });

// Continue an earlier run of this change, or send it now.
const earlier = await draft.findRun();
const outcome = earlier ? await earlier.outcome() : await draft.commit();

// Show if each object is available. A state can be unknown, and then noStatus tells why.
for (const status of await device.workloads.status(shop, { placement })) {
  console.log(status.key.name, status.state, status.noStatus);
}
```

| Method | Draft |
|---|---|
| `native(document, { placement, requestId })` | The objects of a document: an object, or YAML or JSON text |
| `declared(document, { owner, requestId })` and `retireDeclared(path, …)` | An application of the Declarative API: text, an object, or the result of `parse` |
| `as3(declaration, { tenant, owner, requestId })` and `retireAs3(tenant, …)` | One tenant of an AS3 declaration, with its full partition |
| `fast(application, { owner, requestId })` and `retireFast({ tenant, application, … })` | An application that `renderFast(request)` gives |
| `createIapp`, `reconfigureIapp` and `retireIapp` | An iApp service |
| `createIappLx`, `updateIappLx` and `setIappLx` | An iApps LX block |

- The names in a document are those of the
  [application schema](../../docs/design/application-schema.md), such as
  `for_each`. `defineWorkload` returns its argument, and gives TypeScript the
  fields, the links and the entries of each component. An editor then suggests
  them, also in JavaScript. See the [TypeScript guide](typescript.md#types-of-a-workload).
- A link takes a component in `uses`, or in `spec` as `{ ref: "name" }`. For an
  object that the document does not make, give its full path in `spec`, such as
  `rules: ["/Common/_sys_https_redirect"]`. The device must have the object. BIG-IP also has rules
  of its own: this iRule needs an HTTP profile on the virtual server.
- Each commit leaves a [marker](../../docs/guides/object-lifecycle.md#fences-and-before-images) in
  the partition. Before you delete the partition, call `adaptor.recover()` 300 seconds after the last commit.
- `status` changes nothing. A `state` is `available`, `offline`, `absent` or
  `unknown`, and `noStatus` tells why a state is unknown.
- The parameters of an iApp and the inputs of an iApps LX block are a
  `SecretToken`. The resolver in `secrets` gives the value.
- `device.restore(stored)` also gives a `Draft`.

### Deploy an AS3 tenant or an application of FAST

`device.workloads.as3` plans one tenant of an AS3 declaration: text, an object, or
the result of `parse` of `bigip-control/document/as3`. AS3 owns the full partition of
the tenant, and deletes each object that is there and not in the declaration. Call
`compare` before the preview: only a comparison on the device shows what AS3 changes.

```js
// Draft the deployment of the tenant. This step does not use the device.
const change = device.workloads.as3(declaration, { tenant: "Shop", owner: "example-shop", requestId: "shop-1" });

// Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
await change.compare();
for (const { effect, key } of change.tenantReviews.flatMap(review => review.changes)) {
  console.log(effect, key.kind, key.name);
}
```

For FAST, `workloads.renderFast` renders a template, and `workloads.fast` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](examples/adaptor/as3_tenant.mjs) has all the steps. The
[guide](../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

### The sync entry

For a Node.js script, import `bigip-control/sync`. It has
the same names. Each call gives its result, and takes `{ timeout }` in
milliseconds. It accepts only a sync exchange, a sync resolver and a sync
credentials function, and runs them on the thread that waits. `Adaptor.open` refuses an `async` function with an
`UnsupportedError` with the code `bigip.call.async-in-sync`. When the limit
passes, the call throws a `WaitTimeoutError` with the name `TimeoutError`.
Its `run` has the run, if the device admitted it. A limit before the
admission ends the request.

### Errors

Each error of the package, also of a raw call of a driver, a secret or a wrong
argument, has the class of the [taxonomy](../../docs/design/errors.md#one-taxonomy), such as `StaleError`
or `InDoubtError`. `instanceof BigipError` matches each class. `InvalidError`
is also a `TypeError`. A value out of range is an `InvalidRangeError`, which is
a `RangeError`, and `instanceof InvalidError` matches it too. `PartialError` is
also an `AggregateError`. Each error has the read-only fields `code`, `class`,
`retry`, `retryAfterMs`, `delivery`, `operation`, `target`, `device`, `source`,
`native` and `attempts`. A `RefusedError` also has `step`. `cause` has the
error of the layer below. For a network error of this host, that is an `Error` with the
usual `code` of Node.js, such as `ECONNREFUSED`. `retryable()` and `isRetryable(error)` are the one
retry question. An `InDoubtError` is never retryable: keep `error.run.id`, and
do not send again. `console.log(error)` shows the `code`, and
`JSON.stringify(error)` gives the fields, without a cause that is not an error of
the library.

Test `error.kind` before `error.class`. An error in doubt keeps the class of
its last try, so its class can be `unavailable`. A class that this version does
not know is an `UnknownBigipError`, which is never retryable.

### Raw operations of a driver

A `RestDriver` and a `TmshDriver` also have operations that use no adaptor. Each one
gives a Promise, takes `{ ...settings, signal }` and only reads, but for the
`TmshWriter`.

| Operation | Result |
| --- | --- |
| `rest.route(template, ...keys)` | A `Route` with `get`, `head` and `options` |
| `rest.sampleRuleTiming(rule)` | Event counters of one iRule |
| `rest.sampleConnections(port)` | The connection table of one listener port |
| `rest.lookupConnections(query)` | A scoped connection observation matched across both traffic legs |
| `rest.declaredApplications()`, `rest.declaredApplication(path)` | Applications of the Declarative API |
| `rest.checkDeclared(plan)` | What prevents a plan |
| `tmsh.read(query)` | A `TmshOutput` |
| `tmsh.writer({ limitMs, credentials, secrets })` | A `TmshWriter`, which sends each change one time |

An error has the same classes as an [error of the front door](#errors). If your
exchange failed, its error is the `cause`. The sync entry has the same operations with
`{ ...settings, timeout }`.

#### Look up connections across both legs

```ts
const sample = await rest.lookupConnections({
  endpoints: { client: { ip: "2001:db8::80", routeDomain: 7 }, origin: { port: 8443 } },
  maxRows: 100,
});
for (const row of sample.connections) {
  console.log(sample.device.member, row.listener, row.appliance, row.origin);
}
```

Selectors for `client`, `listener`, `translatedSource` and `origin` are combined
with AND. Each selector takes an IP address, a port, or both. The result carries
the physical member, applied query, host read time, and exact `bigint` counters.
The driver fails if the reply exceeds the row budget or fails scope verification.
This live operation uses the native Node driver.

### Count scoped persistence records

Call `device.persistenceCount` on an adaptor device with a protected tmsh
driver. Select a client, a node or an exact member of a fully qualified pool.
Pass the BIG-IP route domain separately, including zero when it is explicit.

```js
const count = await device.persistenceCount({
  by: "poolMember", pool: "/Tenant/App/web", ip: "2001:db8::1", routeDomain: 0, port: 8443,
}, { signal });
console.log(count.device.member, count.records);
```

The result has a `bigint` count, physical member, running build, query and host
read time. Incomplete replies raise `IntegrityError`. The sync entry takes
`{ timeout }` and returns the same observation directly.
[Shared persistence contract](../protocol/docs/connection-sample.md#count-scoped-persistence-records)

### Export original RRD files

Use `device.rrdArchive(request, expected, provider, { signal })` with a
qualified host provider. The result owns the original file bytes and a
verified snapshot receipt. The sync entry uses synchronous provider methods
and accepts a timeout in milliseconds. See the [provider contract and TypeScript
example](typescript.md#export-original-rrd-files).

### Page through projected inventory

Use a connected `RestDriver` to capture related collections from one member and
build. Each request selects catalogue fields from one partition. A scan reads
the captured evidence locally.

```javascript
// Read two kinds of objects one time. After this step, nothing reads from the device.
const snapshot = await driver.inventorySnapshot([
  { authority: "site", kind: "ltm/virtual", partition: "Common", fields: ["default-pool"] },
  { authority: "site", kind: "ltm/pool", partition: "Common", fields: ["description"] },
]);
try {
  // Go through the virtual servers, 50 at a time.
  const scan = snapshot.scan({ kind: "ltm/virtual", fields: ["default-pool"] });
  try {
    let after = null;
    do {
      const page = scan.page(50, after);
      for (const listener of page.rows) {
        // Follow the link to the default pool in the same snapshot.
        const link = snapshot.link(listener.key, "default-pool");
        if (link.reason === "resolved") console.log(listener.key.name, link.observation.key.name);
      }
      after = page.next;
    } while (after !== null);
  } finally {
    scan.close();
  }
} finally {
  snapshot.close();
}
```

A continuation belongs to the scan that produced it. A scan can outlive its
snapshot, and copied rows remain usable after the scan closes. Omit the scan's
`fields` to retain all captured fields, or use `[]` for identity and provenance.
A null continuation means the observed rows are exhausted. Read
`scan.hasCoverage` separately to see whether the source proved completeness.
Projected REST captures leave coverage unproved. The sync entry exposes the same
snapshot and scan types and acquires the snapshot without a Promise.

Use `rest.inventoryDocument(request)` to export one projected read as tagged
JSON with its original generation numbers. The browser WASM SDK can combine
documents from one authority and member using
[the offline snapshot API](../wasm/docs/archive-observation.md#join-projected-rest-evidence-from-a-native-host).

### Refresh selected inventory collections

Keep an inventory set when audit events or another caller identify which
collections changed. Capture the initial plan once, then refresh by kind and
partition. The set reuses the original connection, field selection and row
budget.

```javascript
// Name the two groups of objects, and read them.
const pools = { kind: "ltm/pool", partition: "Common" };
const listeners = { kind: "ltm/virtual", partition: "Common" };
const set = await driver.inventorySet([
  { authority: "site", ...pools, fields: ["description"] },
  { authority: "site", ...listeners, fields: ["default-pool"] },
], { signal });
try {
  // A snapshot does not change, also when the set reads again.
  const before = set.snapshot();
  try {
    // Read only the pools again. The new snapshot has the new pools and the same virtual servers.
    await set.refresh([pools], { signal });
    const after = set.snapshot();
    try {
      console.log(after.view().size, set.projection(listeners).readAtMilliseconds);
    } finally {
      after.close();
    }
  } finally {
    before.close();
  }
} finally {
  set.close();
}
```

A batch advances the revision only after every selected collection succeeds.
Duplicate scopes are read once, and an empty batch makes no device request.
Failed or cancelled refreshes preserve the previous revision. Wait for refresh
to settle before opening a new snapshot or projection. A snapshot already in
use retains its original observations, and a copied projection retains its
capture time. The sync entry takes `{ timeout }` in milliseconds in place of
`{ signal }` and returns directly. Both entries use the Node-API extension.

### Search without refreshing the snapshot

Use `snapshot.search(query)` to page through fuzzy names, typed field values or
IP matches on the snapshot's existing revision. For example, an IP search can
select a single written route domain without collapsing distinct object names.

```javascript
// Find the virtual servers that have this address in route domain 42.
const search = snapshot.search({
  kind: "ltm/virtual",
  partition: "Common",
  criteria: [{ type: "address", ip: "192.0.2.1", routeDomain: { mode: "exact", id: 42 } }],
});
try {
  // The search uses the snapshot. It does not read from the device.
  const page = search.page(50);
  for (const listener of page.rows) console.log(listener.key.name);
} finally {
  search.close();
}
```

See the [shared search semantics](../wasm/docs/archive-observation.md#search-the-pinned-observations)
for field comparisons, route domains and coverage.

### Compose drivers and choose read freshness

Give the adaptor one driver tree per authority. Use
`ListDriver([rest, tmsh], "ordered")` when the same appliance has both
carriers. After a successful read, another driver can supply missing fields.
A read failure permits fallback only when the request did not send.
Existing arrays use the same order.

Use `CachedDriver` for queries that can accept older configuration
observations. `loadKept()` applies the shorter of the driver and call age
limits in milliseconds. Use `load()` for a fresh observation. Qualification,
readback and recovery use fresh evidence.

`device.names("ltm/pool")` reads the key of each pool without its settings.
`namesKept()` also permits a kept answer. `view.readAt` is the time of the
oldest answer in a view. `device.caches()` gives the entries, hits and misses of
each cache. Call `device.clearCaches()` after a change by another program.

If an authority has two drivers of one type, give one of them another `name` in
its options. A view gives the name as the source, and errors and the journal
have it. A recovery needs the name that the run had.

This example reads a pool from an in-memory fixture. Run it in a Node
project with the matching native package. It reports `present` twice
and makes no writes.

```js
import { Adaptor, Connection, FixtureDevice, RestDriver } from "bigip-control";
import { CachedDriver, ListDriver } from "bigip-control/driver";

// Make a pool with one member. The device is only in memory.
const path = "/P/web";
const fixture = FixtureDevice.withPool(path, [["/P/node:80", 2]]);
const rest = new RestDriver(Connection.fixture(fixture));
// Put a list of drivers behind a cache. The cache keeps an object for 60 seconds.
const tree = new CachedDriver(new ListDriver([rest], "ordered"), {
  maxAgeMilliseconds: 60_000,
});

const adaptor = await Adaptor.open({ east: tree });
try {
  const device = adaptor.device("east");
  const key = device.key("ltm/pool", path);
  // `load` always reads from the device.
  const fresh = await device.load({ keys: [key] });
  // `loadKept` can give the object from the cache, if it is less than 10 seconds old.
  const kept = await device.loadKept({ keys: [key], maxAgeMilliseconds: 10_000 });
  console.log(fresh.observation(key)?.presence, kept.observation(key)?.presence);
} finally {
  await adaptor.close();
}
```

With `bigip-control/sync`, import the same composition classes from the
sync entry. Open, load and close without `await`.

[Driver routing](../../docs/design/layers.md#connections-and-drivers) ·
[Observation glossary](../../python-api/glossary.html#term-Observation)

## Modules by layer

`bigip-control` exports all of the binding. Each layer also has a module in a
folder with the name of the layer. In the package, import a layer by its
subpath, for example `bigip-control/adaptor`. The subpaths are `transport`,
`driver`, `model`, `adaptor`, `baseline`, `workload`, `application`, `estate`,
`secret`, `profile`, `document`, `sync` and `protocol`. Each module of the catalogue has a subpath of the model, such as
`bigip-control/model/ltm`: see
[Typed classes for each kind](#typed-classes-for-each-kind). The examples and the tests are
in folders with the same names.
The [layers guide](../../docs/design/layers.md) tells what each layer does.

## API reference

- [`bigip-control/protocol`](docs/javascript/protocol.md)
- [Operations and error codes](../protocol/docs/README.md)

## Rehearse an estate

Use the [checkout fixture](../../fixtures/estate/checkout-rehearsal.json)
to inspect one deployment across separate LTM and DNS authorities. The
[checkout timeline](../../docs/design/checkout-workload.md#checkout-timeline)
shows where the monitor, pool, listener and DNS keys enter the plan.

The [complete program](examples/estate/estate.mjs) builds an
[EstateFixture](../../typescript-api/classes/EstateFixture.html) with the
saved observations and a refusal of the Wide IP change. After you make
the fixture, check readiness before you run it:

[Check the fixture](../../typescript-api/classes/EstateFixture.html#check) and read the
[deployment outcome](../../typescript-api/interfaces/DeploymentOutcome.html).

<a id="check-and-run-the-checkout-fixture"></a>

<!-- example-links: dynamic-javascript-estate -->

```javascript
const report = estate.check();
if (!report.ready) throw new Error(report.blockers.map(item => item.reason).join("\n"));
const outcome = estate.rehearse();
console.log(outcome.mode, outcome.pending.length);
```

[Check the plan](../../typescript-api/classes/EstateFixture.html#check)
· [Rehearse](../../typescript-api/classes/EstateFixture.html#rehearse)
· [DeploymentOutcome](../../typescript-api/interfaces/DeploymentOutcome.html)

From the source tree or unpacked manual, run:

```sh
node bindings/js/examples/estate/estate.mjs fixtures/estate/checkout-rehearsal.json rollback
```

Expect `rolled_back`, one refused DNS publish and five successful
restorations in reverse order. The excerpt also reports the pending count. Expect zero. Pass `deploy` to see six successful writes and `complete`.

Fixture methods are synchronous and use in-memory devices. Connected
[Estate.preview](../../typescript-api/classes/Estate.html#preview) returns
a promise and reads each configured authority. Use the
[estate contract](../../docs/design/layers.md#estate-transactions) for
connected journals and the DNS publication gate. This fixture has no
HA peer and sends no ConfigSync.

<!-- example: source bindings/js/examples/estate/estate.mjs -->

<a id="checkout-fixture-diagram"></a>

![The JavaScript estate checks, applies and compensates the LTM and DNS authorities.](examples/javascript-estate.svg)

The identities in estate previews, blockers, deployment outcomes and release
allocations have a typed `path`. `identity.path?.folder` gives the folder of
the object. If an authority gives an unqualified name, the identity keeps that
name and its `path` is null.

The counters of a profile replay are `bigint`.

## Parse a destination

Run `node bindings/js/examples/model/endpoint.mjs`. To use an address from your
configuration, pass a BIG-IP endpoint as the first argument.

<!-- example: source bindings/js/examples/model/endpoint.mjs -->

## Read an AS3 declaration

Run `node bindings/js/examples/document/as3.mjs`. To read your own declaration, pass its file
as the first argument.

<!-- example: source bindings/js/examples/document/as3.mjs -->

## Read a Declarative Onboarding document as native objects

Run `node bindings/js/examples/document/onboarding.mjs`. To read your own document, pass its file
as the first argument.

<!-- example: source bindings/js/examples/document/onboarding.mjs -->

## Read a pool monitor policy

Run `node bindings/js/examples/adaptor/monitor_policy.mjs`. To use your own policy,
pass a quoted tmsh monitor expression.

<!-- example: source bindings/js/examples/adaptor/monitor_policy.mjs -->

## Inspect virtual-server routes

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/rest.mjs /Common/checkout`.

The example reads one page of a collection and one qualified object. Then it
prints the methods that the device advertises for each of the two routes. A
`RestResponse` has the HTTP status, the repeated headers in `headerEntries`,
and the original body as a `Uint8Array`. To decode the body, use `text()` or
`json()`.

<!-- example: source bindings/js/examples/driver/rest.mjs -->

## Go from a virtual server to its certificate

The program reads an archive. It shows each certificate that the client SSL profiles of a
virtual server use, with its serial number, and tells if the key matches. Run it from the
repository root:

```sh
node bindings/js/examples/adaptor/certificate_path.mjs fixtures/tls-path/backup.ucs /Shop/checkout
```

The virtual server `/Shop/mismatch` of this archive has a key of another certificate, and
`/Shop/locked` has a key with a passphrase.

<!-- example: source bindings/js/examples/adaptor/certificate_path.mjs -->

## Read a topology snapshot

The script reads LTM and BIG-IP DNS objects from an SCF, UCS or QKView. Run it
from the repository root.

```sh
node bindings/js/examples/adaptor/archive.mjs scf fixtures/archive-objects.scf
```

Pass a format, a snapshot path and an optional object folder. The sample
objects are in `/Tenant/App`. One load reads the virtual server and follows its
links. The [typed classes](README.md#typed-classes-for-each-kind) read the
fields.

<!-- example: source bindings/js/examples/adaptor/archive.mjs -->

<a id="tmsh-ssh"></a>

## Read managed objects over SSH

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.
Set `BIGIP_KNOWN_HOSTS` to your OpenSSH known-hosts file. If the SSH service
does not use the default port, set `BIGIP_SSH_PORT`.

If the known-hosts file has no key for the host, the driver records the key and
connects. If the keys are different, the driver refuses the connection. Each SSH
read has a time limit of 30 seconds.

```sh
node bindings/js/examples/driver/tmsh.mjs /Common/checkout
```

The example loads an LTM virtual server. Then it loads the pool and the iRules
that the virtual server uses, and the TCP monitors of the pool. The probe
intervals and timeouts are in seconds.

To use `Connection.shellOverRest`, set `BIGIP_TMSH_TRANSPORT=rest`. This
connection sends the tmsh commands with HTTPS on port 443. To use a different
port, set `BIGIP_REST_PORT`.

```sh
BIGIP_TMSH_TRANSPORT=rest node bindings/js/examples/driver/tmsh.mjs /Common/checkout
```

<!-- example: source bindings/js/examples/driver/tmsh.mjs -->

<a id="rest-request-target"></a>

## Preview a REST request target

The script prints the encoded target of a nested pool-member route. It does not open a
connection. You can pass a qualified pool path.

```sh
node bindings/js/examples/driver/rest_target.mjs
```

<!-- example: source bindings/js/examples/driver/rest_target.mjs -->

## Decode a saved timing response

Run
`node bindings/js/examples/profile/timing.mjs /Common/checkout fixtures/profiler/rule-timing.json`.

Pass the original JSON text to `RuleTiming.parse`, because `JSON.parse` loses
digits of large counters. Event counters are `bigint` values. A counter that is
not in the response is `null`. The script prints the event, the execution count,
the minimum cycles and the abort count.

<!-- example: source bindings/js/examples/profile/timing.mjs -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_timing.mjs /Common/checkout`.

`RestDriver#sampleRuleTiming` gives the device identity, the software version, the
event counters and the warning from the device. The driver compares the device
identity before and after the read. If the device changes, the Promise rejects with a
`BigipError` with the code `bigip.device.identity-changed`.

<!-- example: source bindings/js/examples/profile/sample_timing.mjs -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/profile/sample_connections.mjs 19960` with your listener
port.

The sample has the device identity, the two legs of each connection and exact
`bigint` counters. The driver compares the device identity before and after the
read. If the device does not report a counter, its value is `null`.

<!-- example: source bindings/js/examples/profile/sample_connections.mjs -->

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/driver/declared.mjs /Common/shop`.

`Declaration.plan` opens no connection. For the plan that goes back,
exchange the two declarations.
Draft changes with `device.workloads.declared(document, { owner, requestId })`.
Use a durable journal, load the baseline and review the preview before committing.
Inspect the outcome and its run after the commit.

`declaration.compare` compares a declaration with a saved response. `plan.rehearse`
runs a plan on a device in memory. The `detail` of its error has the `reason`
or the `outcome`.

<!-- example: source bindings/js/examples/driver/declared.mjs -->

[Rules and limits](../protocol/docs/declared.md)

## Use secrets

Give the adaptor a durable `journal` and a resolver in `secrets`.
The transaction stores a `SecretToken` and resolves the value just before the
checked write. The example explicitly accepts the irreversible change and
uses a verified HTTPS exchange to write and confirm a monitor password.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and
`SECRETS_DIRECTORY`. Put the monitor password in `SHOP_CHECKOUT_PROBE`
or in the file `checkout-probe` in that directory. If the device uses a
private certificate authority, set `NODE_EXTRA_CA_CERTS` before starting Node.

```sh
node bindings/js/examples/secret/write_secret.mjs "ltm monitor http" /Common/probe password checkout-probe
```

<!-- example: source bindings/js/examples/secret/write_secret.mjs -->

A resolver is an object with a `resolve` method, or a function. It returns a string,
a `Uint8Array` or a `SecretValue`, or a promise of one of these. If it does not have
the secret, it returns `null` or `undefined`. The library overwrites an array after
its use, so return a new one for each call. This resolver reads version 2 of the
key and value store of Vault:

```js
/** Gives the secrets of Vault to the library. */
class VaultSecretResolver {
  #address;
  #token;

  constructor(address, token) { this.#address = address; this.#token = token; }

  async resolve({ location, version }) {
    // The location of a token has the path and the field, for example "shop/probe#password".
    const [path, field] = location.split("#");

    // Ask for the version of the token. Version 0 is the newest one.
    const answer = await fetch(`${this.#address}/v1/secret/data/${path}?version=${version ?? 0}`, {
      headers: { "X-Vault-Token": this.#token }, signal: AbortSignal.timeout(10_000),
    });

    // Return null if Vault does not have the secret. Each other failure is an error.
    if (answer.status === 404) return null;
    if (!answer.ok) throw new Error(`Vault answered ${answer.status}`);
    return (await answer.json()).data.data[field];
  }
}

// Give the resolver to the adaptor, in the options of Adaptor.open.
const settings = { secrets: new VaultSecretResolver(address, token) };
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a `SecretSource` for each kind of source in the map,
and `forApplication` gives the resolver for one application. The next example makes sure
that an agent can supply the secrets of a plan. It shows the size of each value, or
the reason for a refusal.

Run `node bindings/js/examples/secret/secrets.mjs agent.toml manifest.json`.

<!-- example: source bindings/js/examples/secret/secrets.mjs -->

A `SecretValue` is `Disposable`, so a `using` declaration clears it at the end of the
block. JavaScript cannot overwrite a string, so this clears only the bytes. A failure
is a `BigipError` with a code such as `bigip.secret.not-found`. `console.error` also prints
its `cause`, which can have a part of the answer from the store. Thus write only `code` and
`message` to a log.

[Rules and limits](../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.

```sh
node bindings/js/examples/driver/tmsh_change.mjs /Common/web "Web service"
```

<!-- example: source bindings/js/examples/driver/tmsh_change.mjs -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- An array in the arguments is a list or a group of settings. A `SecretToken` is the place
  for a secret, and only SSH accepts it.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- The `delivery` of an error tells how far the change came.
- `TmshDriver#read` and each method of a `TmshWriter` give a Promise.

[Rules and limits](../protocol/docs/tmsh.md)

## Write your own exchange

To send iControl REST requests with your own HTTP client, give a function to
`Exchange`. It gets a `RestRequest` and returns the `Response` of `fetch`, or an
object with `status`, `headers` and `body`. It can be `async`. The library makes the
requests, checks the answers and puts the value of each secret in the request.

The example uses `fetch`. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and `SHOP_CHECKOUT_PROBE`. Run
`node bindings/js/examples/transport/driver.mjs /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/js/examples/transport/driver.mjs -->

- `device.load` returns a promise for the loaded configuration view.
- Send each request one time, with a time limit, and do not follow a redirect.
- If the function fails, the library reports that the result is not known. Its error is
  the `cause`, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the body after the answer.
- The driver needs the native module of the package, which is for one platform. Without
  it, the constructor throws an error. [Build the
  module](../../docs/build-bindings.md#native-modules-for-your-own-driver) for other
  platforms. There is no such driver in a browser.

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/pool_members.mjs /Tenant/Apps/backend`.

One load reads the pool with its members. If the device does not show that the
member list is complete, the field `members` is not `known`. The device can omit
the address of a member. Then the name of its node has the address. To print the
monitor policy and the revision of the pool, pass `--with-monitor`.

<!-- example: source bindings/js/examples/adaptor/pool_members.mjs -->

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/monitor_timing.mjs /Common/tcp-check`.

The example prints the interval and the timeout in seconds, and the revision of the
monitor.

<!-- example: source bindings/js/examples/adaptor/monitor_timing.mjs -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`node bindings/js/examples/adaptor/virtual_configuration.mjs /Common/frontend`.

The view has the listener, the optional pool and the ordered iRules with one
revision. To use tmsh over HTTPS, add `--tmsh`.

<!-- example: source bindings/js/examples/adaptor/virtual_configuration.mjs -->

## Stream a verified encrypted UCS

Pass the reviewed member identity, archive basename, byte count and SHA-256 to
`device.downloadEncryptedUCS`. The adaptor verifies the physical REST member
before and after the read and streams each part into private staging. Set an
independent `maxBytes` limit. Each staging write accepts the whole part or
throws. After verification, the adaptor flushes staging and returns an
immutable receipt with the exact byte count as a `bigint`.

```js
import { open } from "node:fs/promises";

// Make a new file that only this user can read.
const output = await open(privateStagingPath, "wx", 0o600);
let receipt;
try {
  // The device encrypts the archive. The library writes each part to the file as it arrives.
  receipt = await device.downloadEncryptedUCS(reviewed, {
    async write(bytes) { await output.writeFile(bytes); },
    async flush() { await output.sync(); },
  }, { maxBytes: archiveBudget, signal });
} finally {
  await output.close();
}
```

Publish the staging file after the call returns a receipt and the file closes.
Discard it if either operation fails. Aborting waits for an active write or
flush to settle so the caller can then close staging. The sync entry takes
synchronous `write` and `flush` methods and an optional millisecond `timeout`.

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../reference/javascript/rest/index.html).

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the repository root, run
the script with a method, a route template and the resource keys. Do not escape the
keys.

```sh
node bindings/js/examples/driver/inspect_rest.mjs GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

To add query arguments, put `NAME=VALUE` pairs after `--`. The program prints
the HTTP status, the repeated headers and the exact bytes of the response.

<!-- example: source bindings/js/examples/driver/inspect_rest.mjs -->

## Inspect configured TLS findings

Use the loaded view for certificate details and cipher settings. The results
own their data and neither projection makes a device request.

```javascript
import { certificateFindings, sslProfileFindings } from "bigip-control";

// Load the certificates. A certificate that the library cannot read is in `unread`, with a reason.
const view = await device.load({ kind: "sys/file/ssl-cert", whole: true, partial: true });
const { certificates, unread } = certificateFindings(view);
// Load two SSL profiles, and the cipher group and the rule that they use.
const profiles = await device.load({ keys: [
  device.key("ltm/profile/client-ssl", "/Common/front"),
  device.key("ltm/profile/client-ssl", "/Common/clientssl"),
  device.key("ltm/cipher/group", "/Common/browser-ciphers"),
  device.key("ltm/cipher/rule", "/Common/browser-ciphers"),
] });
const settings = sslProfileFindings(profiles);
```

Include the actual parent profiles and custom cipher groups and rules in the
profile view. Bundle positions start at one and expiry uses signed Unix
nanoseconds as `bigint`. A `null` group result means unresolved, while an
empty list means the profile has no active post-quantum group. Use the same
functions from `bigip-control/sync` with synchronous loads. Use a fresh
handshake for the served certificate.

## Read configured certificate expiry

Load the certificate-file kind into a view and project the file metadata
without making another device request.

```javascript
import { certificateExpiryInventory } from "bigip-control";

const view = await device.load({ kind: "sys/file/ssl-cert", whole: true, partial: true });
const inventory = certificateExpiryInventory(view);
for (const file of inventory.files) {
  if (file.state === "expires") console.log(file.key.name, file.expiresUnixNs);
}
```

Check the inventory's coverage before interpreting an empty report as absence.
A refused kind is retained when the load uses the partial option. Each file
has either an exact signed Unix nanosecond value or a typed unavailable state.
The sync entry exposes the same projection after a synchronous load.

## Collect a fleet TLS receipt

Use the native Node.js adaptor to collect a verified handshake for one enrolled
rollout path. Derive the trust revision from the PEM roots when reviewing the
rollout. The collector uses the path's reviewed verification name and SNI mode.

```js
import { observeTLSServing, tlsServingTrustRevision } from "bigip-control/adaptor";

const trustRevision = tlsServingTrustRevision(caPem);
// Use trustRevision in rollout.required when reviewing the rollout.
const proof = await observeTLSServing(rollout, path, {
  endpoint: "192.0.2.10:443",
  caPem,
  timeoutMs: 2000,
}, async connection => {
  const budgetMs = await connection.remainingMs();
  // Correlate this live flow and read the actual selector on the appliance.
  return readServingAttribution(connection.local, connection.peer, budgetMs);
});
```

Return an empty attribution object if the physical owner and selector cannot be
determined. The resulting receipt keeps those fields unknown. Its observation
time uses whole Unix seconds as `bigint`, and the receipt can be passed directly
to `verifyTLSRollout`. The socket is available only within the callback.
Import the same functions from `bigip-control/sync` for a synchronous callback.

## Verify a fleet TLS rollout

Use the approved rollout, the observed configuration inventory and independent
handshake proofs. Each proof identifies the physical serving member and reports
the observed selector, leaf, verified name and trust revision. Pass an absent
server name for a default-profile path with no SNI. Use `bigint` Unix seconds
for observation times and the evaluation time.

```js
import { verifyTLSRollout } from "bigip-control";

const result = verifyTLSRollout(rollout, inventory, proofs, nowUnixSeconds);
const heldPaths = result.selections.filter(row => row.status !== "verified");
```

A held rollout returns `complete: false`, with fleet-wide reasons in
`scopeHolds` and evidence status for each approved path. A matching configured
leaf can still produce `wrong-served-leaf` when the listener serves an older
certificate. The function is synchronous in both Node.js entry points and
verifies the supplied evidence without contacting the appliance.

## Read an exact TCP connection

Use a native `TmshDriver` and the enrolled physical member, TMOS version
and build. Supply both literal endpoints as `Endpoint` values with ports
and explicit route domains, including zero.

```ts
const query = {
  client: Endpoint.parse("192.0.2.1%0:51000"),
  listener: Endpoint.parse("192.0.2.2%0:443"),
};
const sample = await driver.listenerTCPConnection(enrolled, query, {
  virtualServer: "/Common/checkout",
  virtualAddress: "/Common/192.0.2.2",
}, { credentials, signal });
if (sample.result.match === "unique") {
  const { translatedSource, origin } = sample.result.connection;
  // Either server-side endpoint can be absent.
}
```

`exactTCPConnection` verifies the physical member around the read.
`ownedTCPConnection` also verifies the reviewed floating group.
`listenerTCPConnection` verifies the named virtual and virtual-address
binding around the tuple query. Supply `owner` with the full floating
group path, local CM name and complete peer set. An omitted owner selects
the system local-only group. Ownership reads require protected management
replies. Selector evidence is separate when virtuals share an endpoint.

The sample owns its endpoints and includes exact Unix nanoseconds as a
`bigint`. The async methods accept a signal. Their `bigip-control/sync`
counterparts return the same values directly and accept a timeout in
milliseconds. These live reads require the native host package.

[Installed TCP fixture](test/installed/tcp-evidence.mjs) ·
[Listener binding contract](../../docs/design/agent-sdk-acceptance.md#verify-the-exact-listener-binding)

### Capture a portable TCP receipt

Use `reviewTCPConnection` to prepare a JSON-safe review before giving it to
an authorized host. Its `vantage`, `scopeRevision`, time window, scope, physical
member and query come from your policy. On the host, call
`driver.captureTCPConnection(review, { credentials, signal })`. The async and
sync entry points use the same protected-carrier and native read rules. The
receipt includes the exact operation, including whether it checked a listener
or a floating owner, and keeps absent and ambiguous results distinct.

[Import TCP evidence in the browser SDK](../wasm/README.md#import-native-tcp-connection-evidence)

### Attribute a live TLS socket to a native listener

Use `reviewTLSListener` with the reviewed handshake, exact member and build,
route domain and listener binding. The Node.js host calls
`driver.captureTLSListener(review, caPem, options)` through its protected
tmsh carrier. Both Node.js entry points keep the same verified socket open
while the SDK reads the exact tuple and checks the listener before and after
that read. A floating listener also needs the complete reviewed peer set.

The result includes the handshake and one matching TCP row. Server-side
endpoints are optional because they may not exist during a handshake-only
probe. Application-level selector attribution remains separate.

[Admit the receipt in the browser SDK](../wasm/README.md#attribute-a-verified-tls-socket-to-a-listener)

## Probe an application over HTTP

Use `observeHTTP()` with a literal socket address, the application's HTTP
authority, and a reviewed scope. The authority supplies the TLS verification
name. HTTP/1.x also accepts a separate Host override.

```js
import { observeHTTP } from "bigip-control/transport";

// Send one request to this address, and make sure that the certificate has this name.
const evidence = await observeHTTP({
  endpoint: "192.0.2.10:443",
  authority: "checkout.example",
  vantage: "support-eu1",
  scopeRevision: "checkout-v2",
  resource: "/health",
  protocol: "HTTP/3",
  timeoutMs: 2000,
});
// Show the status, the address that answered, and the time to the headers in nanoseconds.
console.log(evidence.status, evidence.peer, evidence.headersElapsedNs);
```

TLS uses public Web PKI roots by default. Supply
`trust: { mode: "tls", caPem, leafSHA256 }` for private roots and an optional
exact leaf fingerprint. The result owns the observed peer, protocol, status
and retained headers. A response such as HTTP 302 is returned as evidence.
Transport and verification failures raise typed SDK errors. HTTP/3 failure
does not open a TCP connection.

The default entry runs the probe in a native job without blocking the event
loop. The same API in `bigip-control/sync` blocks until the result is available.

To send an observation over an authenticated host channel, pass it to
`httpProbeReceipt` from `bigip-control/transport` or `bigip-control/sync`.
The receipt represents timestamps as decimal strings and TLS fingerprints as
hexadecimal. The [browser verifier](../wasm/README.md#import-native-http-probe-evidence)
matches it against independently reviewed constraints.

## Probe a serving TLS listener

```js
import { probeTLSHandshake } from "bigip-control/transport";

const evidence = await probeTLSHandshake(endpoint, {
  verificationName: "checkout.example",
  sni: "omit",
  caPem,
  timeoutMs: 3000,
});
```

Pass a literal socket address with port, the DNS verification name and the
PEM trust roots. Choose `"send"` for named SNI or `"omit"` for the default
profile. Both verify the name. The result owns the leaf DER and trust-root-set
fingerprint, and records the connection start as Unix nanoseconds.

The main entry resolves a Promise. The `bigip-control/sync` entry returns the
observation directly. Both use the native addon and send no application data.
A certificate refusal raises `IntegrityError` and an exhausted probe deadline
raises `DeadlineError`. Establish the physical member independently if the
listener address is shared. Browser code uses collected evidence through the
rollout verifier.

[Serving evidence contract](../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

### Capture a portable TLS handshake receipt

Build a JSON-safe `reviewTLSHandshake` from the target endpoint, verification
name, SNI mode, timeout, approved roots and observation window. The host can
call `captureTLSHandshake(review, caPem)` in either Node.js entry point.
The SDK compares the supplied CA bundle to the reviewed root digest before
dialing. The resulting receipt contains the actual socket endpoints, start
time, serving leaf and trust digests. Both SNI modes verify the requested DNS
name. Authenticate the native host before using its receipt.

[Verify host TLS evidence in the browser SDK](../wasm/README.md#import-a-verified-tls-handshake)

## Inspect a verified TLS connection

Use `inspectTLSHandshake` from `bigip-control/transport` to correlate the
served certificate with an exact TCP flow while the verified socket is still open.
The callback receives the owned handshake evidence and the actual local and
peer socket addresses. It can use `read`, `write` and `flush` for explicitly
approved application data on that connection.

The main entry returns a Promise for `{ handshake, result }`. Await each
socket operation before starting the next, and bound device lookups using
`await connection.remainingMs()`. The `bigip-control/sync` entry returns
the same shape directly and accepts a synchronous callback. Check the
accepted byte count after each write.

The SDK closes the socket on return and preserves callback errors. Trust
failure skips the callback, and expiry of the original deadline yields no
handshake observation. The browser uses evidence collected by an approved
native vantage.

[Typed inspection example](typescript.md#inspect-a-verified-tls-connection) ·
[Serving evidence contract](../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Find workload associations

Use `adaptor.estate().workloadAssociations(lookup, resolver)` on a native
Node.js adaptor. Look up a provider-qualified workload with
`{ by: "workload", workload: { provider, name } }` or use
`{ by: "object", object: { authority, key } }` to find workloads related to a
native key. A part key preserves its parent.

The resolver returns its attributed sources with a revision, any partial
coverage reason and the association rows. An ambiguous row carries a reason.
Multiple definite matches can coexist. A partial source with no rows may lack
a known revision. The immutable report retains the original selector and
gives navigation evidence without granting write authority.

Pass `{ signal }` to cancel an async lookup. The resolver can observe the
signal to stop its own I/O. Import `bigip-control/sync` for the synchronous
API and supply an ordinary resolver. This connected lookup is a native Node
operation. Browser association support is tracked separately.
