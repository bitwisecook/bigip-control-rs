# Layers, the adaptor and the model

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Appliance adaptor](api/adaptor.md) · [Object model](object-model.md) · [Shared catalogue](shared-catalogue.md) · [Application schema](application-schema.md) · [Native types](native-types.md)

The other design pages tell what the library does. Use this page to find the layer and types that own an operation. It also records the decisions that drove the repository layout.

**Status: draft.** The [decisions](#decisions-that-are-open) at the end are not made.

## System boundaries and a first read

The same [adaptor](../glossary.rst#term-Adaptor) can read a connected authority
or a saved archive. Both return evidence in a [view](../glossary.rst#term-View).
When a caller requests a change, execution admits a checked plan and records
the [run](../glossary.rst#term-Run). An application adds release policy and an
estate adds placement across authorities. The transport carries a native
request chosen by a driver. It does not own application policy.

<a id="control-layer-diagram"></a>

<!-- diagram: linked control-layers -->

![Hosts read through an adaptor. Applications and estates send checked plans through execution. The adaptor selects a device handle for one authority. The handle projects observations and uses its driver and transport.](../guides/control-layers.svg)

[Diagram source](../guides/control-layers.dot) · [Devices and observations](#the-adaptor) ·
[Admission and execution](#virtual-transactions) · [Estate coordination](#estate-transactions)

<a id="archive-read-example"></a>

Run this read-only Python example from the repository root with the Python
binding installed. The fixture contains one virtual server. The adaptor selects
an archive driver for the file, and the view exposes the virtual's typed fields.

<!-- example-links: archive-read -->

```python
from bigip_control import Adaptor, Connection
from bigip_control.model import ltm

adaptor = Adaptor.open({"site": Connection.file("fixtures/checkout.scf")})
device = adaptor.device("site")
view = device.load(ltm.Virtual, "/Common/checkout")
listener = view.get(ltm.Virtual, "/Common/checkout")
assert listener is not None
print(listener.destination)
```

[Python layer guide](../../bindings/python/docs/layers.md) ·
[Python `Adaptor`](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.Adaptor.html#bigip_control.Adaptor) ·
[Python `Device.load`](https://bitwisecook.github.io/bigip-control-rs/python-api/api/bigip_control.Device.html#bigip_control.Device.load)

## Why the code must change

This table records the problems that prompted the workspace redesign. Read the
[workspace package map](workspace.md#directories-and-dependency-direction) for
the current code. Use the [release evidence](acceptance-evidence.md) to check
which native operations have qualified.

| Design goal | Problem in the earlier code |
|---|---|
| One model for every object, every driver and every binding | Five models. A view, a second graph of text nodes, typed configuration records with their own projections, observations keyed by a closed list of ten kinds, and a set of handles in each language. Seven different words for a kind. |
| Kinds, fields and links come from the [catalogue](shared-catalogue.md#sources) | A schema written by hand for five LTM kinds. `load` refuses every other kind. |
| Nine [shapes](application-schema.md#shapes), and [link settings](application-schema.md#links-with-settings) | Five scalar values. No record, list, map, choice or table. A link has no settings. Fields that the schema does not describe become text, which a program cannot read. |
| Every source gives the [same result](api/adaptor.md#equivalence-cases) | Only native REST and archives make a view. tmsh over SSH or REST makes none. One `load` gives a different set of objects for each source. |
| Absent, empty and unread are [three observations](api/adaptor.md#equivalence-cases) | A view cannot tell them apart. |
| Statistics are a facet of each object, from [every driver that has them](#statistics) | A typed reader for each case: iRule timing, connections, the version and the log. Other statistics are plain JSON or text. No catalogue of statistics, no units, no counters with rates, and no tmctl or tmstat driver. |
| An account with a tmsh login shell, a role or one partition [works through the same model](#accounts-roles-and-partitions) | The SSH transport sends a command to a tmsh login shell as the exec command, with its exit status. Only a transaction or a secret goes as input. Roles are not known: a refusal arrives during a change. |
| An Advanced WAF policy and an access policy are objects with parts and an [apply cycle](#apply-cycles), which the adaptor runs by itself | A WAF policy is only a name with its own authority. No driver reads or changes its contents. The stored and active versions of a WAF policy or an access policy are not known, and no driver can apply either one. |
| Each layer has one place | The `bigip-device` package holds transports, four drivers, the appliance client, sessions, typed readers, TLS analysis, backups and Declarative API plans. Each language package has one flat folder. |

## Layers

Each layer uses only the layers below it. A person who looks for the code of a layer finds it in one folder, in Rust and in each language.

```mermaid
flowchart BT
  object["Model · bigip-object"]
  archive["Archive · bigip-archive"]
  tree["Text reader · bigip-conf-tree"]
  conf["Render and validate · bigip-conf"]
  https["HTTPS transport"]
  ssh["SSH transport"]
  files["File transport"]
  shellrest["Shell over REST transport"]
  asmshell["asm over shell transport"]
  rest["iControl REST driver"]
  tmsh["tmsh driver"]
  tmctl["tmctl driver"]
  tmstat["tmstat driver"]
  archived["Archive driver"]
  tmui["tmui driver"]
  adaptor["Adaptor"]
  planner["Planner · one authority"]
  application["Applications"]
  estate["Estate"]
  orchestrator["Orchestrator"]
  execution["Execution and journal"]
  facade["bigip-control and the bindings"]
  tree --> object
  conf --> tree
  rest --> https
  shellrest --> rest
  tmsh --> ssh
  tmsh --> shellrest
  tmctl --> ssh
  tmctl --> shellrest
  rest -.-> asmshell
  tmui --> https
  asmshell --> ssh
  asmshell --> shellrest
  tmstat --> files
  tmstat -.-> ssh
  tmstat -.-> archive
  archived --> archive
  archived --> files
  archived -.-> ssh
  archived -.-> rest
  adaptor --> rest
  adaptor --> tmsh
  adaptor --> tmctl
  adaptor --> tmstat
  adaptor --> archived
  adaptor --> tmui
  adaptor --> tree
  adaptor --> planner
  planner --> object
  application --> object
  orchestrator --> planner
  orchestrator --> application
  orchestrator --> estate
  estate --> object
  orchestrator --> execution
  execution --> object
  execution --> adaptor
  facade --> adaptor
  facade --> execution
  facade --> orchestrator
  facade --> conf
```

The arrows show dependencies, and the dotted arrows are optional features. Secrets and the profiler are services that more than one layer uses. They are not in the figure. The estate uses the values of the model, so the figure has an arrow from the estate to the model. `bigip-call` is below the transports, and every layer can use it. The figure does not show it.

| Layer | Does | Does not |
|---|---|---|
| Model | Kinds, names, values, links, views, drafts, queries, the order from links, the compiled catalogue | I/O. It uses only the Rust standard library. |
| Archive | Opens UCS, QKView and SCF files, decrypts them, and gives each configuration file with its scope | Parse configuration |
| Text reader | Changes configuration text into model input, with the position of each field | Decide which fields are links. The catalogue does that. |
| Render and validate | Changes objects and steps into tmsh text, validates it and removes secrets | Read a device |
| Transport | Carries the requests of one driver, with trust, limits and deadlines. Each driver sits on a transport. | Know the meaning of the requests that it carries |
| Driver | Speaks one native interface: iControl REST, tmsh, tmctl, tmstat, the forms of the Configuration utility (tmui) or an archive. Returns native replies. Gives the native operations of each [apply cycle](#what-each-driver-gives) as plain operations. | Know links, kinds or the model. A driver gives JSON, tmsh text or configuration files. It never decides when to apply, and never applies as a side effect. |
| Adaptor | Binds drivers and archives to the model. `load`, `observe`, `scan`, facets, `describe`, `compare`, `preview` and `qualify` for one device. `units`, and the [`Transactions`](#the-parts) of each device: stage, validate, submit, resolve and release, through the codecs. | Own a plan for more than one device. Admit, journal or decide on a lock. |
| Planner | Pure functions for one authority: differences, the [order of steps](object-model.md#the-order-of-steps), previews and inverses | I/O |
| Applications | Application documents, packs, expansion, naming and ownership | Placement |
| Estate | The [estate definition](estate-definition.md): devices, traffic, placement and rules | Start a connection |
| Orchestrator | Estate and release plans, rollouts, retirement and the decision function | Speak to a device. It uses the adaptor through its interfaces. |
| Execution | Admission, the checked executor, the store, workers, the journal, attempts, and the decisions on locks and fences. It runs each attempt through the `Transactions` of the adaptor. The fixture backend. | Plan, or encode a native step |

**One device and execution.** `device.transaction()` is in the facade. It joins the adaptor, which previews and runs each unit, and execution, which admits, records and resolves each attempt. The `bigip-adaptor` package has no journal and no admission, so a script that only reads or previews needs neither.

**Rule for drivers.** No public type above the adaptor names REST, tmsh, SSH, HTTP status or a native transaction ([adaptor](api/adaptor.md#how-to-bind-a-driver)). A driver is still a public layer, and it mirrors its native API, writes included. A write through a driver is a raw write: it has no fence, journal, preview or outcome. Nothing above the adaptor offers it as a second route: no adaptor call, protocol operation or host resource sends a native write. A native write that the adaptor lacks becomes a semantic operation of the catalogue. A driver holds no semantic logic: it does not plan, compare, classify by the catalogue, choose a strategy, start an attempt or decide a second try after a possible delivery.

**Hosts.** The CLI, a Terraform provider, an Ansible collection and a Kubernetes controller are above `bigip-control`. They use the bindings and are not layers of the library. The CI check of dependencies does not apply to them. See [host integrations](#host-integrations).

### Transports under each driver

The interface of each transport is in `bigip-transport`, which holds interfaces, limits and deadlines and no implementation. A driver takes any value that implements its interface. The program or the adaptor selects that value. A transport can use another driver, so one protocol can travel inside another.

| Driver | Transport interface | Transports |
|---|---|---|
| iControl REST | `HttpExchange`: send one prepared request, get the status, the headers and a bounded body. A carrier that can send several reads in one exchange gives a batch. | HTTPS. For the `/mgmt/tm/asm` routes only, asm over shell: any `ShellCarrier` runs a short script on the device, which sends a batch of requests to the local interface of the WAF service. |
| tmsh | `TmshCarrier`: run one tmsh request that the driver prepared, get the complete output and the exit evidence | SSH with a tmsh login shell, which runs the request as the exec command. Any `ShellCarrier`, which runs `tmsh -q -c` with the request. See [login shells](#login-shells). |
| tmctl | `ShellCarrier`: run one command line in the shell of the device, get the output, the error output and the exit status | SSH with a bash login. SSH with a tmsh login, through `run util bash -c`. Shell over REST, which sends the command through the utility endpoint of the iControl REST driver and reads the status trailer. |
| tmstat | `ByteSource` | A segment file through SFTP. The snapshots that the device keeps. A segment in an archive, through `bigip-archive`. |
| tmui | `HttpExchange` | HTTPS. The Configuration utility has its own login form and session cookie, so the driver does not use the token of the iControl REST driver. |
| Archive | `ByteSource`: give the bytes of one file, with a limit | A local file or bytes in memory. SFTP through the SSH transport. A file download, which the iControl REST driver supplies. |

- **Shell over REST** is a transport package of its own. It was the tmsh over REST transport, and the code now already runs tmsh through the shell. It depends on the iControl REST driver, which runs on the HTTPS transport. The tmsh and tmctl drivers do not know which transport they have. Thus SSH and REST give the same replies, as the [workspace](workspace.md#driver-and-transport-contracts) requires.
- **tmctl** has no tmsh or REST command, so it needs a shell. Only an administrator has one: with a bash login, through `run util bash` with a tmsh login, or through REST. Thus a partition role cannot use the tmctl driver. The capability record of the account shows this.
- **The tmstat driver** reads the statistics segments as files, without a process on the device. Thus it can also read a segment that was saved earlier.
- **The archive driver** is a thin package over `bigip-archive`. It gets bytes from its transport, gives them to `bigip-archive`, and returns the configuration files with their scope and provenance. All format, decryption and limit logic is in `bigip-archive`. The archive codec opens an archive for its first read, and keeps the files in memory for the later ones. This includes the private keys in a UCS, until the device is closed. If the file on the disk changes, open the device again.
- **Engines** such as the Declarative API, AS3, FAST and DO are REST routes of an engine, not interfaces. Their codecs are in the adaptor, over the iControl REST driver. See [engines](#engines).
- **The WAF service** has the protocol of iControl REST, and the `/mgmt/tm/asm` routes pass requests to it. See [Advanced WAF](#advanced-waf). So the iControl REST driver carries it, with its generic parts: paging, batches of reads and tasks. The `asm` codec of the adaptor holds the parts that know the service: a policy by its full path, the bulk task, apply and documents. Asm over shell is a carrier that a profile selects for these routes only. It does not go through the web server, so the rate limits of the web server do not apply. The script goes with each command, so nothing is installed on the device. Only an administrator has a device shell. The carrier refuses every other route without a send.
- The packages make no loop. Drivers and transports depend on `bigip-transport`, not on each other. The exceptions are a package that uses a driver of another protocol: the shell over REST transport and asm over shell depend on the iControl REST driver or a shell carrier. In the figure, an arrow from a driver to a transport shows the transport that the driver uses at run time.

## Where each part lives

### Other repositories

| Repository | Package | Owns |
|---|---|---|
| bigip-archive-rs | `bigip-archive` | Containers and formats: UCS, QKView, SCF and encrypted UCS. Limits on input and expanded size. The scope of each file: base, user, partition or scripts. The digest of the source. One function opens any format and gives a `ConfigSet`. |
| bigip-conf-tree-rs | `bigip-object` | The model: `Kind`, `ObjectRef`, `ObjectId`, values, links, views, drafts, indexes and queries. It loads the compiled catalogue. |
| | `bigip-catalogue` (new) | The catalogue format and compiler, and the model and tmsh parts. See [the catalogue](#where-the-parts-live). |
| | `bigip-conf-tree` | Configuration text to model input, with positions. Links in iRules through the iRules analyser. The older graph and typed records go away when nothing uses them. |
| bigip-conf-rs | `bigip-conf` | tmsh text from objects, drafts and steps. Validation, redaction and transformation. |
| bigip-control-rs | the packages below | Transports, drivers, the adaptor, the planner, applications, estate, orchestrator, execution, secrets, profiler and the bindings |
| f5q-rs | `f5q-query` | The query language and its evaluator, on the views of the adaptor |

### This repository

```text
crates/
  call/          bigip-call          Call, Problem, Delivery, the portable codes, SecretToken,
                                     SecretMap, SecretLookup, and the port that
                                     records an attempt
  transports/
    core/            bigip-transport     the interface of each transport, limits, deadlines, trust
    https/           bigip-transport-https           HTTPS exchange
    ssh/             bigip-transport-ssh             SSH exec, tmsh login shell, SFTP
    shell-over-rest/ bigip-transport-shell-over-rest the device shell through the iControl REST driver
    asm-shell/       bigip-transport-asm-shell       the /mgmt/tm/asm routes through any device shell
    file/            bigip-transport-file            a local file, or bytes in memory
    fixture/         bigip-transport-fixture         a device in memory, for tests
  drivers/
    rest/        bigip-driver-rest   iControl REST: login, routes, objects, collections,
                                     pages, batches, statistics, transactions, tasks, files
    tmsh/        bigip-driver-tmsh   tmsh list, show and change
    tmctl/       bigip-driver-tmctl  tmctl tables, columns and rows
    tmstat/      bigip-driver-tmstat statistics segments read as files
    tmui/        bigip-driver-tmui   the forms of the Configuration utility
    archive/     bigip-driver-archive    a thin package over bigip-archive, and the fields
                                         that only the files of an archive hold
  adaptor/       bigip-adaptor       Appliance, sources, load, views, facets, describe,
                                     compare, preview, units, the transactions of a device,
                                     backup, TLS findings
    src/codec/                       one codec for each driver (rest, tmsh, tmui, archive)
                                     and each service or engine on a driver (asm,
                                     zonerunner, declarative, as3, fast, iapp, do, ts)
  planner/       bigip-planner       differences, order of steps, previews, inverses
  application/   bigip-application   application documents, packs, naming, ownership,
                                     engine applications
  estate/        bigip-estate        the estate definition, placement and traffic
  orchestrator/  bigip-orchestrator  estate and release plans, rollouts
                                     (orchestrator::rollout), decision function
  audit/         bigip-audit         independent configuration audit: compare supplied
                                     projections with observations; no writes
  execution/     bigip-execution     admission, checked executor, store, worker, attempts,
                                     locks and fences, fixture backend
  journal/       bigip-journal       encrypted local store
  secrets/       bigip-secrets       secret values and resolvers
  profiler/      bigip-profiler      timing and connection samples, replay, disassembly
  control/       bigip-control       the one package that Rust users import: the facade only
bindings/
  protocol/      requests and replies, in one module for each layer
  generator/     bigip-control-generator   the generated code of each binding and host
  <language>/    one folder for each layer, with the same names
catalogue/       REST, engine, adaptor, capability and binding parts
```

A package for each layer changes the rule in the [workspace](workspace.md#directories-and-dependency-direction), which permits a package only for a large dependency, a portable part or an interface that other people implement. Each layer here has at least one of these reasons, and the names make the layers visible.

### Names

These rules give each part one name, in Rust and in each binding.

1. **A driver or a transport is the interface or the carrier that it drives:** rest, tmsh, tmctl, tmstat, tmui, archive, shell over REST, asm over shell. Never a module, a service or an engine.
2. **A codec is named for what it encodes:** a driver (rest, tmsh, tmui, archive), or a service or an engine on a driver (asm, zonerunner, declarative, as3, fast, iapp, do, ts). All codecs are in `adaptor/src/codec/`. The features of the adaptor (load, preview, copy, files, statistics, TLS) stay beside it.
3. **One folder for each layer, with the same name in every binding.** A file name says its type: adaptor, device, transaction, run. No file is called `front`. Swift has one SwiftPM target for each layer.
4. **One name for one thing.** `model` is the generated kinds, `estate` is the estate definition, `application` is the application layer, and `rollout` is the coordinator of an estate change. Nothing else uses these words.
5. **No names from history.** `client`, `front`, `managed`, `interface` and the `bigip-` prefix on a folder go. An old public name is deleted in the same change that gives its replacement. There is no alias.
6. **The folder is the package without its prefix:** `crates/estate` is `bigip-estate`, and `crates/drivers/tmui` is `bigip-driver-tmui`.

The async Rust facade has the form of tokio: `bigip_control::Adaptor` is async, and `bigip_control::blocking` is the sync form.

`bigip-control` exports one module for each layer: `transport::{https, ssh, shell_over_rest, asm_shell, file}`, `driver::{rest, tmsh, tmctl, tmstat, tmui, archive}`, `model`, `adaptor`, `planner`, `application`, `estate`, `orchestrator`, `execution`, `secret` and `profile`.

**A home for each concern.**

| Concern | Home |
|---|---|
| `Call`, `Problem`, `Delivery`, the portable codes, `SecretToken`, `SecretMap`, `SecretLookup` | `bigip-call`, below the transports, so a driver uses them without the model |
| The port that records an attempt | `bigip-call`. The adaptor and the worker share it, and neither depends on the journal. |
| The durable store | A port of `execution`. `bigip-journal` is one implementation. |
| Semantic operations, their order, inverses, and the semantic part of a preview | `planner` |
| Units: the native steps, the path, the guarantee and the fence of each. The `Transactions` of each device. | `adaptor`, through the codecs. `units` is pure. |
| The encoding of a lifecycle, native declarations, wire commands, the commit paths | The codec of each driver, in `adaptor` |
| Admission, claims and recovery. The decisions on locks, fences and tokens: when to take, renew, steal and release them, and what proves a steal. | `execution`, through its ports. The native steps of a lock, a fence and a token are in the codecs of the adaptor. |
| Files and artefacts | The native file calls of each driver. The `FileTransfer` interface over them, and its qualification, in `adaptor` |
| Grants and secrets at the point of use | `secrets`, on the worker |
| The audit after a recovery | `adaptor`, with the verifier that a rehearsal also uses |
| Stored previews and plans | `planner` for the format, `execution` for the store |
| The compact catalogue at run time | `bigip-object` loads it, with only the Rust standard library. The compiler and the source importers are in `bigip-catalogue`, with their own dependencies and distribution rules. |

`bigip-conf` stays the offline package for rendering, validation, transformation and redaction. A move of the archive or the model is checked against its consumers. `f5q-rs` moves after the new design is complete, as a separate migration.

### How the code moves

| Now | Goes to |
|---|---|
| The `Transport` interface in `bigip-device/transport.rs` | `transports/core`, as `HttpExchange` |
| The HTTPS implementation in `transport.rs` | `transports/https` |
| The session, exec, shell and SFTP code in `ssh.rs` | `transports/ssh` |
| `managed/tmsh/rest.rs` | `transports/shell-over-rest` |
| The `TmshTransport` and `ChangeTransport` interfaces | `transports/core`, as `TmshCarrier` and `ShellCarrier` |
| `api.rs` `rule_timing`, `connections` and the statistics shape in `managed/rest.rs` | `drivers/rest` for the requests. The adaptor reads them as [statistics](#statistics). |
| `routes*` | The v21 catalogue, endpoint binding and raw inspection live in `drivers/rest`. The browser uses the compact path index. |
| `api.rs`, `api/*`, `response.rs`, `managed/native.rs`, the REST parts of `appliance.rs`, `appliance/artefacts.rs` and `secrets.rs` | `drivers/rest` |
| The rest of `managed/tmsh*`, the tmsh parts of `secrets.rs` | `drivers/tmsh` |
| `declared.rs`, `declared/session.rs` | `adaptor/src/codec/declarative`, over the iControl REST driver |
| `declared/plan.rs`, `declared/compare.rs` | `adaptor`, as the codec of the Declarative API. The planner gives only semantic operations. |
| `declared/rehearsal.rs` | `execution`, as a fixture |
| Format detection, limits, decryption and the digest in `archive.rs` | `bigip-archive` |
| The rest of `archive.rs` | `drivers/archive` for opening, `adaptor` for the source |
| `load.rs`, `managed.rs`, `managed/session.rs`, `backup.rs` | `adaptor` |
| `certificate_files` in `tls/files.rs` | `bigip-archive`. It opens the archive a second time with its own limits now. |
| The rest of `tls/files.rs` | `drivers/archive` gives the parsed X.509 facts as they are. The archive codec in `adaptor` maps them to the certificate fields. See [certificates and keys](#certificates-and-keys). |
| The findings in `tls.rs` and `tls/profiles.rs` | `adaptor`, as an analysis that reads a view |
| `tls/text.rs`, `tls/rest.rs`, the readers in `tls/profiles.rs` | Removed. Certificates, SSL profiles and cipher groups are catalogue kinds. |
| `managed/tmsh/words.rs` | The tmsh quotes go to the text reader in bigip-conf-tree-rs. The shell quotes go to `transports/ssh`. |
| `managed/ltm.rs`, `managed/monitors.rs`, `objects.rs`, the projections in `archive.rs` | Removed. Generated typed objects replace the readers. `bigip-conf` renders text. |
| `managed/connections.rs` | `adaptor`, as a facet that uses `profiler` |
| `bigip-model/ltm.rs` | The LTM pack in the catalogue |
| `bigip-model/rest.rs` | `adaptor`, as the REST source |
| `bigip-model/order.rs` | The order from links goes to `bigip-object`. The device rules go to `planner`. |
| `bigip-model/lifecycle*` | `planner` for lifecycle records, `bigip-object` for catalogue kinds. |
| `bigip-model/observe.rs` | `adaptor` |
| `bigip-model/secret*` | `SecretToken`, `SecretMap` and `SecretLookup` hold no value, so they go to `bigip-call`, where the planner, a rehearsal and the browser can use them. Which fields are secret, and their names, go to the catalogue. `SecretValue` and the resolvers go to `secrets`. |
| `bigip-estate/address.rs` | Removed. The estate uses the address and endpoint values of `bigip-object`. |
| `bigip-orchestrator/application*` | `application` for the document, `orchestrator` for the rollout |
| The journal interface, transaction and fixture backend in `bigip-orchestrator` | `execution` |

The lifecycle records live in `bigip-planner`. The workspace has retired `bigip-device`. The drivers own native operations, the adaptor owns the codecs, and the binding protocol uses those layers for its operations.

### Certificates and keys

A device does not give the bytes of a certificate or a key. REST and tmsh give text that the device parsed from the file. An archive gives the certificate files, but a key file can be encrypted or can be a handle to a hardware module. Each source writes the same facts in different forms, and no source gives a fact that pairs a key with its certificate. The adaptor makes one form, and keeps the evidence for each match.

**What each source gives.** A lab device gave the same text through REST and tmsh.

| Fact | Forms | Value |
|---|---|---|
| Serial number | Decimal when it is small, hexadecimal pairs with colons when it is large, as OpenSSL writes them | `Serial`, the bytes of the integer |
| Expiry | Seconds from 1970, and a text date in GMT | `Time` |
| Fingerprint | The name of the algorithm, `/`, then hexadecimal pairs with colons | `Digest { algorithm, bytes }` |
| Subject and issuer | The parts in reverse order, as RFC 4514 writes them, with commas in values not escaped. tmsh puts quotes around a name that has spaces. | `DistinguishedName`: the text, and the parts when the text is not ambiguous |
| Key type, size and curve | A word for the algorithm and the half, such as `rsa-public` or `ec-private`. The BIG-IP name of the curve. | An algorithm, a half, a size and an `OpenEnum` curve |
| File | The size and a SHA-1 digest of the bytes of the file. This is on certificates and on keys. | `Digest` and `Unsigned` |

- `sys file ssl-cert` and `sys crypto cert` are two kinds for the same file, with different fields. For example, only the file kind has the serial number, and only the crypto kind has the parts of the subject as separate fields. The catalogue makes them one object. The second kind is a view of the same object, and its fields join the fields of the first.
- A bundle object gives the facts of its first certificate. The REST subcollection of the bundle gives each certificate. Each certificate of a bundle is a part of the bundle object.
- A key gives only its algorithm, size, curve, security type and the digest of its file. It has no digest of its public key.

**How the adaptor matches.**

| Match | Proof | Evidence that is not proof |
|---|---|---|
| One file in two sources | The same path and the same file digest. An archive calculates the digest from the bytes of the file. | The same path and the same facts |
| One certificate in two files or on two devices | The same fingerprint. An archive calculates it from the DER bytes. | The same issuer and serial number |
| A key and its certificate | A pair in an SSL profile that a device accepted, in its `cert-key-chain` or its `cert` and `key`. The digest of the public key of each, which only the secrets worker can give. | A pair in text that no device has loaded. The same algorithm, size and curve. The same name without the extension. |

- A device refuses an SSL profile with a key that does not agree with its certificate. A lab test showed this for each way to make the pair: create and modify, client and server profiles, REST, `load sys config merge`, and the replacement of a key or certificate file that a profile uses. Thus a pair that a device gives through REST or tmsh, or that is in an archive that the device made, is proven. A pair in text that the adaptor reads from a different place is evidence only. Keys in a hardware module were not tested.
- The link from a key to its certificate has a setting that tells how it was found: `Proven`, `Consistent` with the evidence that agrees, or `Conflict` with the fact that does not agree. A different algorithm or size is a conflict.
- The planner uses only a `Proven` link for a change that replaces a certificate or a key, such as a renewal. A `Consistent` link gives a warning in the preview.
- The adaptor never reads the private part of a key. The worker gives only the digest of the public key, and only when the configuration permits it.

**From an archive.** An archive has the certificate files, so the archive driver reads them, and the archive codec in the adaptor fills the same fields that REST and tmsh give. This is a codec, not an analysis, and it needs no package of its own.

- The third-party `x509-parser` package reads PEM and DER. The archive driver writes its result in the forms above: names in reverse order, the BIG-IP names and sizes of curves, the size of a DSA key from its prime, and the BIG-IP word for the algorithm.
- The parser is a feature of the archive driver, so a build that does not need certificates does not include it.
- `bigip-archive` gives the certificate and key files with the other files, with their scope. A configuration and its archive can use different folders for one file, so the driver matches the last two parts of the path.
- The equivalence cases include certificates and keys. An archive, REST and tmsh give the same values for the same file. tmsh and REST describe only the first certificate of a bundle in the file object.

### Code that belongs in the other repositories

Some code here does the same work as code in bigip-conf-tree-rs or bigip-conf-rs, or is model code that does no I/O. It moves, so that each fact and each syntax has one implementation.

| Here now | Also in | One implementation in | Reason |
|---|---|---|---|
| `bigip-estate/address.rs`: `Endpoint` and `Prefix` | `bigip-conf-tree` values for addresses, route domains and destinations, and `bigip-object` values | `bigip-object` | Three types for one value. An endpoint in an estate must compare equal to the same endpoint in a view. |
| The tmsh quotes in `managed/tmsh/words.rs` | The quotes in the tmsh renderer of `bigip-conf` | The text reader in bigip-conf-tree-rs, beside the code that removes them | A word that one quotes and the other reads must give the same value. The shell quotes are not tmsh syntax, so they stay with the SSH transport. |
| The order of steps in `bigip-model/order.rs` | The dependency order of the tmsh renderer in `bigip-conf` | `bigip-object`, from the links in the catalogue | Two orders from the same links can disagree. The planner adds the rules of the device, such as the steps that a transaction cannot hold. |
| Configuration text in `tls/text.rs` and `tls/profiles.rs` | The text reader | The text reader and the catalogue | The TLS kinds are objects like other kinds. The analysis reads a view, not text. |
| `object_to_scf_stanza` in `objects.rs` | The tmsh renderer of `bigip-conf` | `bigip-conf` | The copy here loses fields. |
| Which fields are secret, in `bigip-model/secret/map.rs` | The REST, tmsh and binding names of each field | The catalogue | It is a fact about a field. |
| Calls to `bigip_conf_tree::parser::helpers` from `managed/tmsh/output.rs` and `tls/text.rs` | | A public interface of the text reader for tmsh output | The helpers are internal. The tmsh driver needs one stable call that gives model input. |

`bigip-object` uses only the Rust standard library. It holds the format of the compact catalogue and loads it. `bigip-catalogue` holds the compiler and the source importers, depends on `bigip-object` for the format, and has its own dependencies. Thus the order is: `bigip-object`, then `bigip-catalogue`. Both are in bigip-conf-tree-rs, and `bigip-conf-tree` and `bigip-conf` read no network. The code that moves to them must keep these rules.

### Bindings

Each language package has the same layers, with the names of that language. Generated model classes are in the model layer.

| Language | Example |
|---|---|
| Python | `bigip_control.transport.ssh`, `.driver.tmsh`, `.adaptor`, `.model.ltm`, `.planner`, `.estate`, `.orchestrator` |
| Go | One package for each layer: `bigip/transport/ssh`, `bigip/driver/tmsh`, `bigip/adaptor`, `bigip/model`. The model is one package, because kinds link to each other in cycles. |
| Java | `io.github.bitwisecook.bigip.adaptor` and so on |
| TypeScript | Subpath exports: `bigip-control/adaptor`, `bigip-control/model/ltm` |
| Tcl, Ruby | Namespaces `::bigip::adaptor`, `BigIP::Adaptor` |
| C, C++ | One header for each layer, and one generated header for each module of the model |

The protocol names each request with its layer, as in `adaptor.load` or `driver.tmsh.query`. A request to a driver names its transport, as in `{"transport": "shell-over-rest"}`. Tests, examples and manual pages are in the folder of their layer. A [driver that the user writes](#sources) is a class, function or procedure in the driver layer of the binding, which Rust calls in the same process.

**Shared semantic types, in the style of each language.**

- A loaded view owns immutable observations, and traversal is local. `load` and `extend` do the I/O. A link gives its target key, its settings and its resolution, with a result for each item of a collection that is partly loaded.
- Read views, edit proxies or builders, and desired specifications are separate generated types. They keep untouched, set, clear to the default, explicit null, remove an entry, and pending input apart. Known kinds have typed references. A kind that is installed at run time has a validated tagged value and a descriptor.
- The optional form of the language is only for real optionality. Fields not read and not supported stay separate. An endpoint is the address, the route domain and the port, with a conversion to a native socket form where one exists. Decimals and counters stay exact, durations and units are typed, and unknown enum words stay. Each binding has one immutable endpoint family with semantic equality and a matching hash, so the same endpoint parsed twice, or loaded through the estate and the adaptor, is equal. The original spelling stays for diagnostics. One canonical grammar, or generated fixtures, keep parsing equal.
- Typed descriptors for known fields and kinds, and a checked parser for names that are dynamic. A field name that does not exist is invalid input. A known field that the driver could not read is `unread`. Write types are generated as well as read types, with a constrained escape for an enum value that is not known.
- Keys of a customer pack encode the owner and the value type of the field or slot. A static language refuses the wrong kind when it compiles. A dynamic language checks it in the setter, with the same schema. A plugin does not need the core classes generated again or subclassed.
- Previews, qualifications and outcomes are typed. A local session, view, draft or provider is not a run ID that can be serialised. Collections have the familiar type for their purpose: a map, a list or a lazy result. Examples are type-checked and run against the installed package.

| Language | API and extension design |
|---|---|
| Rust | Small typed traits, owned interchange, borrowed views for local traversal, and `#[non_exhaustive]` result enums. A boundary for async providers of different types, and the blocking facade for scripts. `Send` only where the registration promises concurrency. The layout of traits stays private. |
| Swift | A SwiftPM target. Value types, enums with associated values, `async throws`, `AsyncSequence`, actor isolation and `Sendable` providers where they are needed. Ordinary initialisers beside result builders. A strict Swift 6 fixture already ran the sync C trampoline, with retain and release of its context. |
| C | Headers for each layer, a status with an error out parameter, tagged values, and explicit rules for retain, free and borrowed buffers. Versioned provider tables with user data, so a caller writes a source, rule, allocator or deployer without JSON. Tests for a failed registration, a close during a call, and a duplicate or late completion. |
| C++ | RAII for local handles, views of bytes and strings, ranges, and variants with typed errors. Adaptors for a subclass and for a callable. A remote abort and a close that can fail stay explicit. The error state of a callback belongs to its call. Errors are exceptions only. |
| Go | Interfaces that the consumer owns, `Func` adaptors, `context` for I/O, `errors.Is` and `errors.As`, and `runtime/cgo.Handle` with the lifetime of the registration. Extension ports are open on purpose: `DeploymentTarget` now has an unexported method, so no other package can implement it. Model types in a package with no cycles. Generic package functions for typed lookup of fields and slots. The module declares Go 1.26. The adaptor and the protocol client use cgo to call the linked SDK. |
| Python | `Protocol` interfaces, typed mappings and edit proxies, context managers, explicit sync and async provider contracts, and packaged type information. Async functions run on the loop that owns them. The floor is Python 3.11, for `ExceptionGroup`, `TaskGroup` and `asyncio.timeout`. The attribution of an exception is never in mutable state of the last call. |
| Ruby | Callables and blocks for providers, `Enumerable`, keyword arguments, immutable value records, and published RBS signatures. References to providers stay marked for the GC. Exceptions and runtime affinity are handled at the native boundary. Work without the GVL only when foreign callbacks return through a context that Ruby owns. |
| Tcl | TclOO objects for every handle with state, such as an adaptor, a transaction or a snapshot; a command only for a pure function on values. Command prefixes, typed dicts and lists, byte arrays and channels, and a short `-errorcode` prefix with structured details. Callbacks run on the thread of the interpreter. Completions queue back to that interpreter, and pending requests settle when the command or the interpreter is deleted. Tests on Tcl 8.6 and 9. |
| Java | Records, typed collections, functional interfaces and `AutoCloseable`. Blocking I/O, which suits virtual threads, is the main form, and `AsyncAdaptor` gives `CompletableFuture`, as [async calls](async-calls.md#java) say. JNI needs an attached JVM thread for callbacks and the deletion of global references, so a scoped executor or a deliberate attach, detach and teardown. A failure goes back by call ID. The manual states the floor, and the examples compile against it. |
| Kotlin | A typed facade over the JVM library with `suspend`, `Flow`, `fun interface`, nullability annotations or explicit wrappers, and sealed outcomes. It is the one async form of Kotlin, and does not export the Java `AsyncAdaptor`. The durable handle stays available across a cancellation of a coroutine. An installed consumer compiles before the API is promised. |
| JavaScript and TypeScript | In the main entry, connected I/O always returns a Promise and takes an `AbortSignal`. The [sync entry](async-calls.md#javascript-and-typescript) is for Node scripts. Navigation of a loaded view is sync. The Node-API addon queues connected work off the event loop. The raw protocol entry runs synchronously. Discriminated unions, branded keys with a check at run time, and exact `bigint` counters. Tests cover `AsyncLocalStorage`, the shutdown of a Worker and bounded callbacks. |
| Browser WebAssembly | Offline archives, fixture execution, planning and pure rules, with an API that suits its capabilities. An archive reader in the browser is an observation source. It needs no driver settings and no device transport. Live execution can use an authorised service. It accepts `File` and `Uint8Array`, runs large work in a Worker, and says who owns a reader and its children. The reader declares `free()` in its types, or gives owned decoded results. |

### Documentation diagrams

The vast majority of design, guide, and reference pages should show what the subject is and where it fits. Use a small diagram that highlights the subject in its layer and shows the caller, adjacent components, or BIG-IP boundary that the reader needs to understand. Use the same overview with a highlighted subject across related generated reference pages. A short index or lookup page can link to the relevant overview. Include a text equivalent in the caption or nearby prose.

Define each shared structure or workflow once. Keep its components, relationships, and boundaries independent of the language. Render the same source with the public type, method, and package names from the corresponding binding. Give a binding its own diagram when a real difference changes the architecture or flow, such as a browser using an offline archive. Verify the labels against the binding and the relationships against the current design or fixture.

Use descriptive headings and show the public signature and fields near the top of a reference page. Link the subject to its architecture, design and usage guides. Give each entity a scenario and a syntax-highlighted example in the native language. Use the same glossary across the suite and link terms at their point of use. Where the renderer supports it, provide definition hovers and links from diagram nodes and code identifiers. Give headings, diagrams and examples stable fragments.

Document async and sync behaviour on the operation that has it. Explain what it reads or changes, what state it requires and what transition it can cause. If a method admits a run, distinguish stopping the wait from stopping the run and show how to recover its outcome. Verify the diagrams and runnable examples in the native manual and its offline package.

The [binding scenarios](../../bindings/scenarios.toml) and their [renderer](../../tools/binding_scenarios.py) already share estate topology across language examples. Reuse that approach in the manuals and generated reference, deriving names from the binding catalogue where available.

### How the layers stay separate

- A CI check compares the dependencies of each package with the figure. It fails on an arrow that points up or sideways.
- A public signature names only types of its own layer or of a lower layer.
- Drivers do not depend on `bigip-object`. They return native replies. A driver reads only its native part of the catalogue, such as its routes or tables, and loads that part without the model types.
- A driver depends on `bigip-transport`, not on a transport package. A test gives each driver a fixture transport.
- Above the adaptor, only the interfaces of the adaptor give access to a device.

### Portability

| Builds for WebAssembly | Needs a network or a process |
|---|---|
| `bigip-object`, the catalogue, `bigip-archive`, the archive and tmstat drivers with the file transport for bytes in memory, the adaptor with only the archive source, the planner, applications and the estate | The HTTPS, SSH, shell over REST and asm over shell transports, the REST, tmctl and Declarative API drivers, the journal |

## The catalogue

One catalogue holds every fact that more than one layer uses. The model, each driver, the adaptor and each binding read it. Today these facts are in separate files and in code: the REST routes and fields, the tmsh topics, the LTM schema in Rust, the list of approved writes, the kind lists and the coverage of the bindings. Most facts apply to more than one driver. For example, the members of a pool are a block in tmsh and in an archive, a subcollection in REST, and a list of addresses with one port in a declaration. They are one field of the model, so one entry must describe all three forms.

Every entry has one [ID](shared-catalogue.md#sources), such as `ltm/virtual#default-pool`. Each part adds facts to the same IDs. No part copies a fact from a different part.

| Part | Facts | Who reads them |
|---|---|---|
| Model | Kinds, families, aliases, fields, shapes, value types, units, keywords, enumerations, defaults, links and their settings, parts, unique fields, the [content form](#content-forms) of each text field. The fields that only a replacement of the object can change, the fields that the device sets, and the schema version of each kind. Composite fields, which keep a flag and a value as one item. Presets, which are named sets of values over real fields. The display name of each field. | `bigip-object`, the text reader, `bigip-conf`, the planner |
| tmsh | The component path of each kind, the native name and syntax of each field, list operators, the commands and their arguments, the effect of each verb, the way to send each content form, and the path rules of each command that reads a file | The tmsh driver over each transport, the archive driver, `bigip-conf` |
| REST | Routes and methods, the collection of each kind, the `tm:` kind string, the REST name and JSON form of each field, query options, `selfLink` rules, tasks and transactions, the file transfer routes and the folder of each | The REST driver, the shell over REST transport |
| Declarative API | Classes, their properties, and the kinds and fields that each class makes | The codec of the Declarative API |
| WAF | The entities of the WAF service and their routes. For each field: the REST name and JSON form, the name in the policy document, the enumeration, the validation, the conditions, and the inheritance from a parent policy. The tasks and their effects. See [Advanced WAF](#the-waf-part-of-the-catalogue). | The WAF driver, the adaptor, `qualify` |
| tmstat | Tables, columns, sizes, types and merge rules. The key columns of each table and the kind and fields that they identify. The statistic that each column gives, with its unit. | The tmctl and tmstat drivers |
| Adaptor | The operations: inputs, results, errors and effects. Facets and their sources. The equivalence of a field across drivers, with the known differences. | The adaptor, `qualify`, `describe` |
| Cycle | The [apply cycles](#what-the-catalogue-declares): the owner and members of each cycle, the markers that each driver reads, the apply and its properties, the atomic unit of a store, the activation, the effects of the switch, and the effect on traffic | The planner, the adaptor, `qualify`, `describe` |
| Capabilities | Evidence for each operation, kind or family, driver, schema range and build range | `qualify`, `describe`, the manuals |
| Errors | Each [error code](errors.md#structured-fields) with its class, retry advice and message template. The native message IDs and statuses of each driver that map to it. The retry class of each operation of each driver. | Each driver, the adaptor, the binding generators, the manuals |
| Bindings | The name of each item in each language, its native type, its member page, examples, scenarios and fixture tests. The name, type and documentation of each item in each [host](#host-integrations): Terraform attributes and blocks, and Ansible options. | The binding generators, the host generators, the manuals, the coverage check |

- **One map from native to model.** The tmsh, REST and Declarative API parts each map a native name to a field ID. Each codec is generated from its map. A codec written by hand is necessary only for a difference that the map cannot express, and the catalogue records that difference.
- **tmsh text is one syntax.** SSH, shell over REST and the text in an archive use the tmsh part. Thus the archive and tmsh drivers cannot disagree about a field.
- **Replacement and device values are facts.** The model part tells which fields only a replacement of the object can change, and which fields the device sets, such as a generation. The planner and each host read the same facts. No host guesses them.
- **Each kind has a schema version.** The digest of the compiled catalogue changes with each build. The schema version of a kind changes only when a field of that kind changes its name, shape or meaning. A host that keeps state, such as Terraform, uses this version to upgrade its state.
- **Operations are data.** An operation entry gives the generators of the bindings their signatures, errors and doc text. Coverage then becomes a check that each binding has a member for each operation entry, not a list that people write by hand.
- **Capabilities are data.** The list of approved writes in `appliance.rs` becomes entries in this part. A lab run adds evidence, and a review accepts it.

### Layers of the catalogue

The [shared catalogue](shared-catalogue.md#sources) has three layers: captured, reviewed and compiled. Each part above has all three.

- **Captured.** Public F5 property tables, the REST routes, tmsh topics and `help` output, and the schemas of the Declarative API. They give names, simple types, defaults and access flags.
- **Reviewed.** Packs give the facts that a capture cannot: links and their targets, shapes, parts, link settings, aliases, units, keywords, the equivalence across drivers, and the effect of each command.
- **Compiled.** One file with one digest for all parts. A view records the digest, so an observation, a plan and an audit name the same rules. Each package loads only the parts that it needs.
- **Generic catalogue pack.** Each kind in the REST routes or the tmsh topics gets an identity, its captured fields and observe-only mode. Thus `load` accepts every kind, and a generic object shows its fields.
- **Private packs** add facts from private data, and the [rules](shared-catalogue.md#public-and-private-packs) for them do not change.

The text reader keeps the iRules registry for syntax, such as the headers and blocks of a stanza. The fields and links come from the catalogue. The [licence rule](shared-catalogue.md#licences-of-the-sources) means that the public catalogue contains no data from that registry.

### Gathering native facts

The captured layer of each part comes from a method that gives the same result each time. Each run records the image and build, the provisioned modules, the account and the digest of each input and output. Two runs on the same image and profile must give the same bytes.

| Part | Method |
|---|---|
| Model and tmsh | Decode the schema data that the software image contains. No device is necessary. |
| REST | Make the list of routes from the image. Then send a fixed list of reads, with fixed names, to a lab device with a known provisioning profile. Remove the fields that change, such as generations and times, and sort the result. |
| Declarative API | The REST part for the resources. The request and reply of the application from the image and from fixed lab requests. |
| WAF | Decode the entity schema that the software image contains. The WAF service makes its routes and checks its values from this schema, so it is complete for the build. Then prove [coverage of the GUI](#coverage-of-the-gui) on a lab device. |
| Content forms | Make one object of each kind in a test partition, on a lab device with each provisioning profile. Write a value with line breaks into each text field through each path, then read it back. A sweep of the default objects is not sufficient: it finds only fields that have a value, and most fields of access policies exist only in a configured policy. |
| Files | For each account role, try each upload and download route and each shell path, and try each command that reads a file with a file in each folder. |
| tmstat | Each segment describes its own tables and columns. Read that description from every segment of a lab device with a known provisioning profile. A table can be present only when its module is provisioned, so the union of more than one profile is necessary. To join tables to kinds, make a fixed set of objects in a test partition, and record which rows have their keys. |

The results of these methods are private, as the [licence rule](shared-catalogue.md#licences-of-the-sources) says. They are evidence for the reviewed packs, not a part of the public catalogue.

### Where the parts live

The format, the compiler and the model part are in `bigip-catalogue` in bigip-conf-tree-rs, because `bigip-object` and `bigip-conf` read them. The tmsh part is also there, because the text reader and `bigip-conf` use it. The REST, Declarative API, WAF, cycle, adaptor, capability and binding parts are in `catalogue/` in this repository. The cycle part is here because the planner and the adaptor read it, and it names kinds and fields only by the IDs of the model part. They extend the IDs of the model part, and the same compiler builds them. A part never changes a fact from a part below it.

| Now | In the catalogue |
|---|---|
| `catalogue/v21-routes.json`, `rest-property-metadata.json.gz` | Captured layer of the REST part |
| `catalogue/tmsh-v17-topics.tsv` | Captured layer of the tmsh part |
| `catalogue/ltm-virtual-fields.toml`, `bigip-model/ltm.rs` | Reviewed layer of the model, tmsh and REST parts |
| `managed/tmsh.rs` component map, `ObjectKind`, `lifecycle::Kind` | Generated from the tmsh and model parts |
| `WRITE_CAPABILITIES` in `appliance.rs` | Capabilities part |
| `bindings/coverage.toml`, `bindings/scenarios.toml` | Bindings part. Coverage becomes generated, except for the examples and the tests. |
| `catalogue/tmm-opcodes.json` | Stays a profiler table. It describes iRule bytecode, not the device configuration. |

## The model

### Values

A field holds one of the [shapes](application-schema.md#shapes). The scalar types follow [native types](native-types.md).

```rust
pub enum Value {
    Scalar(Scalar),
    Record(Fields),                 // named fields, in catalogue order
    List(Vec<Value>),               // the order is significant
    Map(Entries),                   // stable keys; the order is kept where the pack says
    Choice { alternative: Arc<str>, fields: Fields },
    Code { language: Arc<str>, text: Arc<str> },
    Table(Table),                   // typed keys and values, such as data-group records
    Document(ContentRef),           // digest and format, not the content
}

pub enum Scalar {
    Text(Arc<str>), Integer(i64), Unsigned(u64), Decimal(Decimal),
    Flag(bool), Choice(OpenEnum), Keyword(Arc<str>),
    Duration(Duration), Time(SystemTime),
    Address(Address), Interface(Interface), Endpoint(Endpoint), Host(Host),
    Port(u16), PortRange(RangeInclusive<u16>), Mac([u8; 6]),
    Path(ObjectPath), Secret(SecretToken),
    Serial(Box<[u8]>), Digest(Digest), DistinguishedName(DistinguishedName),
}
```

- `OpenEnum` keeps a word that the pack does not know.
- A numeric field that also accepts a word holds `Keyword` for the word.
- `Decimal` is an exact scaled number, as [interchange](api/README.md#interchange-and-versions) requires.
- `Serial`, `Digest` and `DistinguishedName` hold the facts of [certificates](#certificates-and-keys) in one form, whatever form the source wrote.

### State and origin

A field is not only a value. Each field has a state, as the [adaptor](api/adaptor.md#one-meaning-for-each-field) specifies.

```rust
pub enum FieldState {
    Known { value: Value, origin: Origin },
    ExplicitNull,
    Unset,                          // proof that the source omitted it
    Unread(UnreadReason),           // the source did not give it
    Opaque(Raw),                    // a value that the pack does not understand, kept as it was
}
pub enum Origin { Explicit, Default { version: Version }, Inherited { from: ObjectRef, revision: Option<Revision> }, Calculated }
pub enum UnreadReason { NotRequested, NotVisible, Truncated, Unsupported, Failed(Problem) }
```

- The text reader stops writing defaults in as words. A default is `Known` with `Origin::Default`.
- An empty member list is `Known(Map(empty))`. An omitted list is `Unset`. An unread page is `Unread`.
- A field that the catalogue does not describe is `Opaque`, under its native name. A program can read it. The model searches only `Opaque` and `Code` values for names, and marks those links `Via::Text`.
- A host that keeps state keeps its earlier value for an `Unread` field and gives a warning. It never reports a change or a deletion for that field. A host shows the `Opaque` fields of an object in one map, under their native names, and does not manage them.

### Links

A link can be at any depth in a value, and it can have settings.

```rust
pub struct Link {
    pub path: FieldPath,            // ["profiles", "/Common/http"], ["actions", 0, "pool"]
    pub target: Target<NodeId>,
    pub settings: Option<Fields>,   // context, ratio, order
    pub via: Via,                   // Field, Code { command }, Text
}
pub enum Target<N> {
    Node(N),                        // the object is in the view
    Missing { name: ObjectPath, reason: MissingReason }, // the name stays
}
pub enum MissingReason { Absent, NotRead(UnreadReason), OutsideView }
```

- `Object::link("default-pool")` keeps its meaning. A dotted path or a `FieldPath` reaches a link in a record or map.
- `Via::Code` carries the iRules command that names the object, from the iRules analyser. The model stops searching code word by word.
- A family target, such as `ltm profile *`, resolves to the actual kind.
- The catalogue declares the shape of each link: one name, a list, the keys of a block, a name inside a part or after a keyword of a variant, a family, a kind chosen by a field of the entry, or a link held outside the configuration. It also declares whether the device protects the link and whether drafts hold it. [Policies](policy-content.md#links) list the shapes with examples.

### Input

Every source fills the same record. The values are still native text, so one function in `bigip-object` normalises every source.

```rust
pub struct Input {
    pub kind: Kind,
    pub name: Option<Box<str>>,
    pub fields: BTreeMap<Box<str>, Raw>,    // keyed by native name
    pub parts: Vec<Input>,
    pub omitted: Omitted,                   // which fields the source proves are not set
    pub revision: Option<Revision>,
    pub span: Option<Span>,                 // the position in text, for text edits
}

pub enum Raw {
    Word(Box<str>),
    Words(Vec<Box<str>>),
    Block(Vec<(Box<str>, Raw)>),            // tmsh braces or a JSON object, in order
    Json(serde_json::Value),
}
```

`Raw::Json` needs a dependency. It can be a feature, or the REST source can turn JSON into `Block` first. See [decisions](#decisions-that-are-open).

### Views, indexes and queries

`View::build` makes these indexes one time: by kind and family, by folder, by partition, the users of each object by field, and the parts. A query never scans every object for a kind.

| Operation | Returns |
|---|---|
| `view.of_kind(kind)`, `view.within(folder)`, `view.in_partition(name)` | A lazy iterator in a stable order |
| `view.select(query)` | Objects that match a kind or family, a folder, a field predicate and a link predicate |
| `ObjectRef::relative_to(folder)` | The name without the folder, to compare two tenants |
| `object.field(path)` | The `FieldState` at a path |
| `object.follow("default-pool.members.node")` | Each target, or the `NotLoadedError` or `NotFoundError` of each step |
| `object.links()`, `object.links_at(path)` | Every link with its path, settings, state and source |
| `object.used_by()`, `object.used_by_field(field)` | Reverse links from the index |
| `object.walk(direction, filter, limit)` | Each reachable object one time, with the path to it. The visited set and the limit are part of the walk. |
| `Collection` | One type for every list, map, set of parts and query result. It keeps the order, and it gives an item by key or by position. |

The model gives these queries only. The query language in f5q-rs uses them.

Several configuration files of one device make one view. Several devices make a set of views, one for each authority. A link never crosses an authority. The estate joins views by native key.

### Coverage and facets

```rust
pub struct ReadCoverage {
    pub read: BTreeMap<Kind, PartitionScope>, // what was read in full, for each kind
    pub visible: PartitionScope,          // the partitions that the account can see
    pub facets: BTreeSet<Facet>,
}
pub enum PartitionScope { All, Partitions(BTreeSet<Box<str>>), None }
pub enum Facet { Running, Active, Persisted, State, Statistics }
```

- `ReadCoverage` and `PartitionScope` are the part of the public [`Coverage` and `Scope`](api/README.md#common-records) that one read of one device proves. The public records add the authority, the times and the consistency.
- `Active` is the version in effect of an owner with an [apply cycle](#apply-cycles). For other kinds it is equal to `Running`.
- *Not found* needs `read` and `visible` to cover the scope of the name.
- The adaptor finds `visible` from the role of the account, or from the source. A UCS archive is `All`. The caller can no longer say `whole` without evidence.
- State and statistics are facets of the same object, such as `member.facet(Facet::State)`. They use the same values as configuration. Each facet has its own revision.

### Drafts

A draft records its baseline, the paths that you changed and the clears that you asked for, as the [adaptor](api/adaptor.md#one-pool-without-an-estate) specifies. An edit can be at any path in a value.

| Edit | Effect |
|---|---|
| `set(object, path, value)` | Sets a scalar, a field of a record or the alternative of a choice |
| `clear(object, path)` | Returns the field to its default. This is not the same as an empty value. |
| `insert(object, path, key, value)`, `remove(object, path, key)` | Adds or removes one entry of a map, and leaves the other entries |
| `move_entry(object, path, from, to)` | Changes the position of an entry in a list or a positional map |
| `link(object, path, targets, settings)` | Points a field at objects, with the settings of each link |
| `set_settings(object, path, settings)` | Changes the settings of one link, and neither end |
| `rename`, `move_folder`, `delete`, `add`, `add_part`, `reviewed` | As now |
| `converge(object, desired, managed)` | Makes the edits that give each field in `managed` its value in `desired`. A field in `managed` that has no value in `desired` gets `clear`. A field that is explicit null in `desired` gets `ExplicitNull`, where the kind permits it. A field that is not in `managed` does not change. If the object is absent, `converge` adds it. |

- **Desired state.** A host, such as Terraform or Ansible, says what one object must be, not which edits to make. `converge` changes that statement into the edits above, so the planner and the preview stay the same. A Terraform resource manages all the fields of its schema. An Ansible task manages only the options that it gives.
- **Values known later.** In a host plan, a value can come from another resource that is not applied yet, such as an address from a cloud provider. `set` and `converge` accept `Pending` for such a value. The preview shows the step with "known after apply" and its footprint. `qualify` refuses a draft that still has a `Pending` value. At apply the host gives the value and qualifies the draft again. If the value changes the footprint, the units or the guarantee of the stored preview, `qualify` refuses with `StaleError`, code `bigip.preview.changed`,.
- The catalogue tells which kinds and fields a draft can change. An observe-only kind, an `Opaque` field and an `Unread` field refuse an edit.
- An edit keeps the `FieldState` before it. Thus `preview` shows the value before, and refuses an edit that starts from an unread value.
- An edit uses the catalogue name of the field. A binding changes only the case.
- In the protocol, a draft finds an object by an index from position to object, not by a scan.

## The adaptor

### Select an authority

The adaptor binds a driver and a journal context to each named authority.
Select a [device handle](../glossary.rst#term-Device-handle) from the adaptor before you read objects or draft
a change for that authority. Selecting the handle does no I/O. The device
uses the driver that the adaptor bound to it.

An estate orders work across authorities. It uses adaptor device handles
for the individual reads and changes. The model describes a device object
in a configuration view. That object is a value from a source. The adaptor
device is the handle that selects and uses the source.

### Sources

One interface reads native data for the adaptor. The code that joins one driver to this interface is the **codec** of that driver, as the [adaptor](api/adaptor.md#how-to-bind-a-driver) says. Each codec is in the adaptor package, beside the interface. On this page, a *binding* is always a language package.

```rust
pub trait Source: Send + Sync {
    fn identity(&self, call: &Call) -> Io<'_, DeviceIdentity>;
    fn read(&self, call: &Call, plan: &ReadPlan) -> Io<'_, Batch>;
}

pub struct ReadPlan { pub kinds: BTreeSet<Kind>, pub names: Vec<ObjectRef>, pub facets: BTreeSet<Facet> }
pub struct Batch { pub inputs: Vec<Input>, pub coverage: ReadCoverage, pub provenance: Provenance }
```

| Source | Uses | How it reads a kind |
|---|---|---|
| REST | `bigip-driver-rest` | One pager for every collection, with the subcollections expanded. Statistics for the statistics facet. The [activation](#apply-cycles) of each access profile, from its active generation and its apply marker. |
| tmsh | `bigip-driver-tmsh` over the SSH or the shell over REST transport | `list` for configuration and `show` for state. The text reader reads the stanzas. |
| Archive | `bigip-driver-archive` over a file, SFTP or a REST download, and the text reader | Each file with its scope and positions |
| Declarative API | The `declarative` codec over the iControl REST driver | Declared resources, as objects of their kinds |
| WAF | The `asm` codec over the iControl REST driver, through HTTPS or asm over shell | Each entity of the WAF part, with one pager for each collection. The policy document through the export task. The [activation](#apply-cycles) of each policy. |
| tmctl | `bigip-driver-tmctl` over SSH or shell over REST | Statistics only. Rows of the tables that the catalogue joins to the kind. |
| tmstat | `bigip-driver-tmstat` over a file, SFTP or an archive | Statistics only, from segment files, with the merge rule of each column |
| A user driver | The driver layer of a binding | It gives `Input` records |

**Two entries for a provider of the customer.** Both end in the same observations, so a view does not know its source.

| Entry | Gives | For |
|---|---|---|
| A user driver, through `Source` | Native `Input` records, which its codec reads | A native protocol or format that the program reads itself |
| An [`ObservationSource`](api/README.md#signature-conventions) | Canonical `Observation` records, in the form of the catalogue | Data that is already canonical, such as a cache, a collector or an inventory |

- The adaptor changes each `Batch` of a `Source` into observations through the codec. An `ObservationSource` enters after the codec, at the same point.
- The adaptor checks each observation against the catalogue: the kind, the key, each field and its value type, the coverage and the provenance. A view from either entry is equal to a view from a built-in source for the same data, and the [equivalence cases](api/adaptor.md#equivalence-cases) test this.
- An `ObservationSource` only reads. A write needs a driver.
- **Registration.** `adaptor.add_source(source, place)` registers either entry for an authority, with the place where the core can call it, as [async calls](async-calls.md#rules-for-every-language) say. Its results are typed. An `Observation` is present, absent, or unread with a reason. A failure is a `Problem` with its class. A class that the adaptor does not know is `Unknown`, and it is never retryable.

The [equivalence cases](api/adaptor.md#equivalence-cases) are one test suite. Each source must pass it for each fixture.

### Load

- `load` reads each target kind of a `follow` path, not only the first.
- It reads two times and compares revisions, as now, for every source that has revisions.
- `observe` is a `load` of one key with a projection. It gives the `Observation` that the planner uses, so the planner keeps its interface.
- `extend` reads only the kinds that are missing.
- `preview` calls the planner and the codecs, and does no I/O. It uses the baseline that the view or the transaction already holds, and gives each input that it does not have as a requirement. An operation without a capability record for any version is a blocker, so the preview is not ready. A view does not have the version of the device, so only `qualify` refuses a record for another version. `load` reads. `qualify` reads again and checks, but gives no authority to write. Admission in the durable journal comes before the first effect, and a `prepare` that stages or locks is an effect.

### Writes

A write goes through these layers. No layer skips one.

```text
draft      ─► planner     differences, steps in a safe order, the inverse
preview    ─► adaptor     qualify: capability, fresh baseline, footprint, expiry
qualified  ─► execution   admission, journal, identity of the attempt
attempt    ─► driver      the native operation, through its transport
receipt    ─► adaptor     readback with load, and the verifier
```

The planner gives semantic operations, such as "set the ratio of this member". It never gives REST or tmsh. The codec of each driver encodes the operation.

| Driver | Native form of one step | Atomic unit | Protection against a concurrent change |
|---|---|---|---|
| iControl REST | Create, modify, replace or delete of one object | A REST transaction | A [fence](#fences) in the same transaction. 21.1.0.4 gives no ETag and ignores `If-Match`. |
| tmsh | One tmsh command | A `cli transaction`, or `load sys config merge` | A fence in the `cli transaction`. A merge cannot hold a fence. |
| Declarative API | The declaration of one application | One declaration | The version of the declaration |
| WAF | A create, modify or delete of one entity, an import of a whole policy, or an apply | One bulk task of the WAF service, for one policy. The service rolls back the whole task when one request fails. The WAF service is outside BIG-IP transactions. | A check of the stored revision of the policy before the bulk task and before the apply |
| Archive | None. An archive is read-only. | | |

- A codec can make the footprint wider than the step, for example a write of the whole list of a wide IP. The preview shows the actual footprint, as the [canonical change example](api/adaptor.md#canonical-change-example) says.
- An entry of an object, such as a pool member, has its own create and delete. `Edit::Add` and `Edit::Delete` name the entry, and the operation has an inverse. The entry shares the fence of its object. REST sends one request for each entry of a pool or of a DNS server, so the other entries do not change. A write of the member list of a pool resets each field that the list leaves out, in every member, so no codec sends one. A wide IP stores its pools in one ordered list, so REST writes the whole list, and the footprint names each entry of the list. tmsh uses `add`, `modify` and `delete` on the collection.
- A new object carries its new entries in its create. A delete of an object can be reversed when the draft also deletes each of its entries.
- The members of a DNS pool and the pools of a wide IP have a place with a meaning. A new entry without a place goes after the last one. A place that another entry has is a blocker. The planner refuses a new entry when the read did not show the place of each other entry.
- No device has qualified a create or a delete of an entry. `qualify` refuses it until a lab record exists.
- `qualify` refuses a write until a capability record exists for the operation, the kind, the driver and the build. The list of approved writes in `appliance.rs` becomes such records.
- Apply, save and activate are three separate operations. `save sys config` and policy apply are never a side effect of another operation. When to save is a [decision of the user](#decisions-of-the-user). The [apply cycle](#apply-cycles) of a kind is a step of the plan.
- The device saves its configuration by itself shortly after a WAF change, with the unsaved changes of all sessions. The adaptor cannot prevent this, so `qualify` treats each WAF change as a save.
- A write that was possibly delivered is never sent again on a different transport.
- A secret field accepts only a secret reference. The resolver of the driver, in the worker, resolves it just before the write, and the driver writes it. No other layer holds the value.
- **Secrets from a host.** A host can give a secret value in memory, such as a Terraform ephemeral value or an Ansible Vault value. A resolver for supplied values holds it for one call and gives a reference to the draft. The value goes through a native callback of the binding, in the same process. It never goes into a temporary file, a preview, a view, a journal or a stored preview. See [the path of a value](secrets.md#the-path-of-a-value). The device does not return a secret, so the planner cannot compare it. Each secret field has a version that the host sets. The planner writes the secret again when that version changes, or when the evidence is `unknown`, as [which version is on the device](secrets.md#adaptor) says. The `$M$` text is different after each write, so its digest is never a version.
- **Stored previews.** A preview has a stored form and a digest. It records the baseline revision of each object in its footprint, and it holds no secret. Another process, such as `terraform apply` after `terraform plan`, loads it and qualifies it again against a fresh read. If a baseline changed, `qualify` refuses with `StaleError`, code `bigip.preview.changed`, and gives the new preview. The baseline revision is the generation of each object. A stored preview records its units, their guarantees and the digests of their staged content. It makes no stage and no lock. The [prepare](#virtual-transactions) runs at apply.
- **Writes in parallel.** One process can write from more than one thread, such as Terraform, which applies up to ten resources at a time. The threads share the sessions of the appliance. Each write is a [unit](#the-parts) with its own fence. Execution admits units with separate footprints in parallel, up to a limit for each appliance. A unit with a conflict key that another unit holds waits for the [lock](#locks). The order of the links still applies: a unit waits for the units of the objects that it links to.
- **The journal is an interface.** Execution writes to a store that the host gives, such as a file, a database or the private state of a Terraform resource. Every live write has a durable journal, also a write to one object: the convenient one-device API uses a local journal. Thus a run can always [resume](api/adaptor.md#the-executor-port-of-a-host) after a timeout or a stop of the process.
- The typed writes now in the code stay as they are during the move. These are `ensure_rule_source`, `ensure_attachments`, `edit_attachments`, `Writer::run`, `merge`, `edit` and `apply_declared`. Then each one becomes a step of this path, which a codec encodes from the native operations of a driver.

### Apply cycles

In some modules a write stores a change, and a second operation puts it into effect, as the [application schema](application-schema.md#policy-apply) says. Advanced WAF policies, access policies and LTM policy drafts work like this. AFM firewall and NAT rules are compiled and deployed by the device after the commit, or on demand. A program never asks for the apply. It gives the desired state, and the adaptor stores the change, applies it and checks the result.

The work has three parts, and no part does the work of another:

- **The drivers** give the native operations of the cycle: store, read the markers, start the apply and follow it. See [what each driver gives](#what-each-driver-gives).
- **The catalogue** says how each cycle works: which kinds and fields it covers, how to read its markers through each driver, and how its apply behaves. See [what the catalogue declares](#what-the-catalogue-declares).
- **The adaptor** runs the cycle from these facts. The core has no rule for one module. See [what the adaptor does](#what-the-adaptor-does).

```rust
pub struct Activation {
    pub owner: ObjectRef,              // the object that an apply acts on: the WAF policy, the access profile, or the device for the firewall
    pub stored: Revision,              // the version that the device keeps
    pub active: Option<Revision>,      // the version in effect; None if never applied
    pub unapplied: Unapplied,          // Yes, No or Unknown: stored changes that are not in effect
    pub applier: Applier,              // Plan, Device or Both: who can put a change into effect
    pub source: SourceId,
}
```

| Kind | Owner of the apply | Stored | In effect | Apply |
|---|---|---|---|---|
| Advanced WAF policy | The policy | Each entity of the policy in the WAF service, and the modified flag of the policy | The revision of the last apply, in the history of the policy | The apply task of the WAF service |
| Access policy | The access profile | The access policy, its items and agents, and their customization objects | The active generation of the profile | The generation action `increment` on the profile |
| LTM policy | The policy | The draft | The published policy | `publish` |
| AFM firewall and NAT rules | The device: one compiler for every firewall and NAT object | Policies, rules, rule lists, address and port lists, and their attachments | The deployed rules: the compile and deploy times, the active compiled set, and the activation time of each context and policy | None by default: the device compiles and deploys after each commit. In on-demand mode, a `run` of the compilation, then a `run` of the deploy. |

#### Facts from the lab

Tests on 21.1.0.4 gave these facts. The evidence is private.

| Cycle | Fact | Effect on the design |
|---|---|---|
| WAF | A change through REST, the device shell or a tmsh document load only sets the modified flag. The next apply puts every stored change into effect. | An apply also takes the changes of other writers. `qualify` checks for them. |
| WAF | The apply is a task. The Configuration utility starts it, then reads the task by its ID until it ends. | The executor follows the task |
| WAF | A bulk task carries several requests. When one request failed validation, the service rolled back the others, and the task state said that it is a transaction. | The atomic unit of a WAF change is one bulk task for each policy |
| WAF | The Configuration utility saves one form as one bulk task with a request for each part of the policy, and then deletes the task | The bulk task is a normal path, not a special one |
| WAF | With real-time automatic apply, which some templates turn on, the device applied the policy by itself after a change | A change in several requests could go into effect half done. The activation shows the device as an applier, and pending can clear without the plan. |
| WAF | The audit log of the policy kept the entry of a change that the bulk task rolled back. It names the Configuration utility as the component also for a REST change. | The readback is the evidence. The audit log is a hint, and cannot tell who made a change. |
| Protocol security | The security profiles for FTP and SMTP have a stored and an active copy, like a WAF policy. The Configuration utility puts a new profile into effect in the same action that stores it. | A cycle record for these profiles, with the apply in the same step as the store. The apply through the service alone is not tested yet. |
| Access | A change of a policy item marks the access profile as "apply required". The statistics of the profile give this marker. The configuration of the profile does not change. | `unapplied` comes from the statistics facet of the owner, not from its fields |
| Access | The generation action `increment` on the profile, through REST or tmsh, is the apply. The active generation of the profile goes up by one, and the device makes a new snapshot of the policy for new sessions. | The active revision is that counter |
| Access | An apply with nothing pending also raised the counter and made a new snapshot | An access apply is not idempotent. The executor never sends it again, and checks the counter. |
| Access | A change of a setting of the profile, such as the inactivity timeout, did not mark the profile as "apply required". If it takes effect without an apply was not tested. | The catalogue marks each field as inside or outside the cycle. A field without evidence is inside. |
| Access | The generation action has a third value for policy sync across devices, which the device sets by itself. A marker of the profile says if it changed since the last sync. | Policy sync is a second cycle across devices. Not tested yet. |
| AFM | A change of an attached policy, of one of its rules, or of a list that a rule uses starts one compile and one deploy by itself. The command returns first; the deploy ends a few seconds later. A policy that nothing uses is not compiled. | A stored change is not proof of enforcement. The readback waits for the deploy. |
| AFM | A change of an address list that a policy uses did not change the generation of the policy, and the device enforced the new list | The owner of the cycle is the device, not the policy. A baseline of the policy alone misses the change, so the footprint of a list includes the policies and contexts that use it. |
| AFM | Three changes in one transaction gave one compile and one deploy | Group the changes of one release in one unit |
| AFM | With on-demand compilation, a change waits as `pending-compilation`, and a `run` compiles and deploys it. With on-demand deploy too, the compile ends at `pending-deployment`, and a second `run` deploys. A `run` with nothing pending is refused, through tmsh and REST. | A lost reply of a `run` is resolved by reading the status. A second `run` is refused, so it never doubles. A `run` puts the changes of every writer into effect, as a WAF apply does. |
| AFM | In on-demand mode, a change of the content of an address list or a port list waits for an apply, also when it is made as `net address-list` or `net port-list`. So does a rule of a rule list. A change of the `description` of a list does not wait, and neither does an address list that no rule uses. | The catalogue has both names of the lists as members, and the descriptions as fields outside the cycle. A create or a delete of an address list has no apply of its own: the change of the rule that uses it brings the apply. |
| AFM | BIG-IP refuses on-demand compilation while a firewall schedule exists, with `01070734:3`. It also refuses a new schedule in that mode. | `load` reads the mode with a schedule, and the preview refuses the two together with `bigip.firewall.schedule` |
| AFM | The two modes are settings of the device | The plan never changes them. `qualify` reads them. |
| AFM | A compile that fails was not reproduced | What stays in effect after a failed compile is not known yet. Until it is, a failed status stops the run. |

#### What each driver gives

Each driver gives the operations of a cycle in its own protocol, as plain operations with native replies. A driver does not know that the operations form a cycle.

| Cycle | Driver | Store | Unapplied | In effect | Apply | Follow |
|---|---|---|---|---|---|---|
| WAF policy | WAF, over HTTPS or the shell | Entity requests, and a bulk task that carries them | The modified flag of the policy | The history revisions, and the apply tasks that are open for the policy | Start the apply task | Read the task by its ID |
| WAF policy | tmsh | A load of a policy document | Not tested yet | Not tested yet | Not tested yet | |
| Access profile | iControl REST | Each object of the access policy | The apply marker in the statistics of the profile | The active generation of the profile | A modify of the profile with the generation action `increment` | Read the active generation and the marker |
| Access profile | tmsh | The same objects | The apply marker in `show` of the profile | The active generation, through REST | `modify` with `generation-action increment` | `show` of the profile |
| LTM policy | iControl REST and tmsh | The draft | A draft exists | The published policy | `publish` | Read back |
| AFM | iControl REST and tmsh | Each object | `pending-compilation` or `pending-deployment` in the current state of the firewall | The compile and deploy times, the active compiled set, and the container statistics of each context | None, or `run` of `on-demand-compilation` and then of `on-demand-rule-deploy`: a `run` command through REST | Read the current state until it is `quiescent` or failed |

- The iControl REST driver gives the native calls of a bulk task: create, read and delete. The `asm` codec keeps a bulk task until it resolves it, and deletes it through the driver in `release`. The task with its state is the receipt.
- A carrier that cannot read a marker gives `Unknown`. The adaptor then reads the marker through another driver of the same session, or treats the cycle as pending.

#### What the catalogue declares

The cycle part of a pack describes each cycle as data. A new module needs a new cycle record, not new code.

- **The owner and its members.** The kind that an apply acts on, and each kind and field that the apply covers. For an access profile, these are its access policy, the items, the agents and their customization objects. For a WAF policy, these are all its parts. Each field is inside the cycle, outside it, or without evidence. A field without evidence is inside.
- **The form of the stored version.** A revision of the owner, as for a WAF policy and an access profile, or a separate object, as for an LTM policy, whose draft is an object of its own until a publish.
- **The markers.** How each driver reads the stored revision, the active revision and `unapplied`, from a field, a statistic or a task.
- **The apply.** The operation for each driver, and its properties: it takes every change that is not applied; it is a task; it is idempotent or not; the device can apply by itself, and which setting turns that on.
- **The atomic unit of a store.** For a WAF policy, one bulk task.
- **Concurrency and duration.** How many stores and applies of the cycle the device can run at the same time, and for which scope: the device, the module or the owner. Also the expected duration of each step, from the lab. See [long waits](#long-waits-deadlines-and-cancellation).
- **Activation.** `copy` or `in-place`, as [virtual transactions](#each-kind-in-the-switch) say, and the effects of an attach on the virtual server, such as the profile that the device adds for a WAF policy.
- **The effect on traffic.** An access apply acts on new sessions only. Sessions that exist keep the snapshot that they started with. This is true for an apply in place, and not for a switch to a copy. A WAF apply acts on the next request.
- **Cycles across devices.** Replication of WAF policies and policy sync of access profiles, with their markers. Not tested yet.
- **An owner that is the device.** One cycle can cover every object of a module on the device, as the AFM compiler does. The cycle then has phases, such as compile and deploy, and a mode setting of the device for each phase says if the device or the plan starts it.
- **A cycle without an apply.** The format allows the apply `none` with a marker, for a module that puts a change into effect later without a command. The readback then waits for the marker. AFM in its default mode is such a cycle.

The format of the catalogue holds all of these from the first build, before a pack gives a record. Thus a new cycle is a new record, and the format does not change.

#### What the adaptor does

The adaptor runs each cycle without a request from the program.

1. **Load.** `load` gives the activation of each owner with the object. A pending change that no plan of this session made is a foreign change.
2. **Observe.** `observe` reads the stored and the active facets. `compare` compares the desired value with the stored value, and reports pending and foreign changes separately. A stored value that is not in effect is not the desired state.
3. **Plan.** The planner finds the owner of each changed field from the catalogue. It groups all stores for one owner, and adds one apply after them. The apply comes before any exposure, such as a link from a virtual server to the profile or the policy. A change of a field outside the cycle has no apply.
4. **Qualify.** `qualify` refuses an owner with foreign pending changes, because the apply would put them into effect too. With an explicit approval, the preview lists them as changes of the apply. It refuses a WAF plan with more than one bulk task for one policy when the device can apply by itself. The preview tells that an access apply acts only on new sessions.
5. **Execute.** With the activation `copy`, the adaptor stages and applies a copy, and the [switch](#the-commit-point-is-a-switch) attaches it. With `in-place`, the executor stores the change as one unit, reads it back, reads the stored revision again, starts the apply and follows it. The receipt of an apply holds the active revision from before it.
6. **Resolve.** A lost reply of an apply never goes again. For an access profile, a second apply would make a second snapshot. For a WAF policy, it would also take the changes of other writers. The executor needs proof that the apply is the one of this attempt: the task ID of the apply, or a record of the device that names the attempt. A higher revision alone is not this proof, because another writer can apply too. Without proof, the attempt stays unresolved, and the outcome gives two separate verdicts: the attempt is not attributed, and the effect that the device shows now is or is not the desired state.
7. **Read back.** The apply succeeded when its attributed proof exists, nothing is pending, the revision in effect is newer than the receipt, and the stored values are the values of the plan.
8. **Inverse.** The inverse restores the stored values and applies again. For a WAF policy, it imports the minimal document saved before the change, or a history revision. A restored value has no effect without that apply.
9. **The device as applier.** When the device can apply by itself, the plan still reads back the activation. Changes that the device applied from learning are reported as device changes, apart from drift.

- **Automatic mode.** The device compiles and deploys after the commit, so the commit of a change to an attached policy is an effect on traffic. The plan checks the exposure prerequisites before that commit. When the program asks for a verified active rule, a path that only stores the change gives a blocker.
- **A cycle that the device owns.** For AFM, the compile and the deploy are a lifecycle of the device, separate from the commit of the configuration. `load` gives its state with the device, not with a policy.
  - **Pin each phase.** The plan records the mode of each phase, automatic or on demand, and the inputs that it qualified: the pending changes and the contexts. `qualify` refuses a plan when changes of another writer are pending. Before a compile or a deploy on demand, the executor reads the pending changes again. If another writer added a change, the phase would take it too, so the executor stops and qualifies again.
  - **Record before the effect.** The executor records the request of each phase in the journal before it sends it.
  - **What a marker proves.** The state `quiescent`, a newer time, an active context and the name of a compiled blob show that the device made progress. They do not show whose change it compiled, because another writer can start the same phase, and a blob name can occur again. A lost reply is resolved only with proof that names the attempt. Without it, the attempt stays unresolved, and the outcome reports the effect that is active now as a separate verdict.
  - **Readback.** The readback of a unit waits until the state is `quiescent`, the deploy ended after the commit, and each context that the unit changed shows an activation time after the commit. Then it reads the rules in effect and compares them with the plan.
  - **A failed compile** is an error of the unit. The outcome tells what stays active: the rules in effect, read from the device, not assumed.
  - **Proof before the code uses it.** Test in the lab: a foreign change that arrives between the two checks; automatic deploys that join; an LTM publish and an access apply that another writer advanced; and a compile or a deploy that stops in the middle.
- **Holding an apply.** A release can store a change in one step and apply it in a later step, for example in a maintenance window. The default is to apply after the stores. Between the steps, the owner shows pending, and other plans refuse it.
- **Pin what the apply puts in effect.** An apply takes every pending change of its owner. The plan records the content that it intends to put in effect. Immediately before the apply, the executor reads the pending changes again, and stops if another writer added one. The preview shows the remaining interval. A higher generation shows that some apply ran, not which one: attribution and a verified activation need proof of the content or of the attempt.
- **Four facts, kept apart.** The stored content and its coverage, the identity in effect and its evidence, the work that is not applied, and the exposure to traffic.
- **Access.** The planner finds each profile whose snapshot in effect depends on a changed object: shared agents, customization, AAA servers, macros and per-request policies. Each owner has its own apply and rollback. An extra increment of the generation does not make a profile setting safe that was not qualified. The readback checks new sessions, and the dependencies that sessions in progress use stay.
- **WAF.** A preparation that is not attached can still save the changes of other sessions, because the device saves by itself. Admission includes that effect.
- **External selection.** A policy that a system outside the device selects by name, as for PEM, has a user without a link in the configuration.
- **One object in two cycles.** Some parts of a WAF policy have a second cycle, from staging to enforcement. See [staging, learning and updates](#staging-learning-and-updates).

### Transactions

A transaction must give the same result when the network fails, a driver connects again, the REST service of the device restarts, or the agent restarts. The adaptor always knows if a change committed. If it does not know yet, it knows how to find out. A second attempt never applies a change two times, and never writes over the change of another writer that uses the same rules.

#### Facts from the lab

Tests on 21.1.0.4 gave these facts. The evidence is private.

| Path | Fact | Effect on the design |
|---|---|---|
| REST | A transaction has an ID, a state, an idle limit of 120 s and an execution limit of 300 s | Stage content before the transaction starts. Queue and commit in less than the idle limit. |
| REST | Each token of the same user can read and commit the transaction. A different user cannot see it. | After a new login, the adaptor resolves the transaction with the same account, through the driver. Another account resolves only through the fence. |
| REST | A second commit of a completed transaction applies it again, also over a later change of another writer | The driver never sends a commit again. It reads the state. |
| REST | A restart of the REST service removes open and completed transactions. A commit sent during the restart was applied, and then the transaction was not found. | "Not found" is not proof that nothing changed |
| REST | A commit completes when the client goes away | A lost reply means "possibly committed" |
| REST | No ETag, and `If-Match` has no effect | There is no conditional write. The fence is the protection. |
| REST | `generation` is one counter for the device. Each object has the value of its last change. | The revision of an object is its generation |
| REST | A validation, and then a commit of the same transaction, works | The switch validates its transaction just before it commits it. A preview and a prepare open no REST transaction. |
| tmsh | A `cli transaction` through input has no ID and always exits 0. A failure is in the error output. | The driver reads the error output. The fence identifies the result. |
| tmsh | A line with a syntax error is not in the transaction, and tmsh goes on. A `submit` then commits the other lines, with the fence, and says `Command OK`. Each line that tmsh takes prints `Command added to the current transaction`. | The driver sends the lines first without the `submit`. It sends the transaction only when tmsh took each line. |
| tmsh | A transaction without a `submit` is lost at the end of the input, with each login shell and through the REST shell | The first send changes nothing |
| tmsh | The `submit` finds what a line does not show, such as a name that exists. It then refuses the full transaction. | After each refusal of a `submit`, the adaptor reads the fence and the objects |
| tmsh | Before the `submit` line reaches tmsh, a lost connection removes the transaction. After that, tmsh commits, also when the client is stopped or gone. | After a lost connection, the result is in doubt until the fence is read |
| tmsh | `load sys config merge` is atomic, but it modifies an object that exists, a fence too | A merge cannot be a fence |
| tmsh | A script body cannot go in a `cli transaction` | Stage it first, by digest |
| Both | A second create of the same data group fails the full transaction, from REST or tmsh | The fence works across drivers |
| Both | Delete of a data group that is not there fails the full transaction | A fence can also be a token that a step consumes one time |

#### The parts

```text
change set ─► units ─► attempt ─► receipt ─► outcome
  planner      adaptor   execution  driver      adaptor
```

```rust
pub struct Unit {
    pub id: UnitId,
    pub device: DeviceRef,
    pub principal: PrincipalRef,        // the account; resolution needs the same one
    pub path: CommitPath,               // RestTransaction, TmshTransaction, Merge, Declaration, WafBulk, Apply, Single
    pub guarantee: Guarantee,           // AtomicFenced, Atomic, PerStep
    pub fences: Vec<Fence>,             // one for each conflict key, from the key and its baseline
    pub staged: Vec<StagedContent>,     // content by digest, made before the unit
    pub baseline: Vec<(ObjectRef, Revision)>,
    pub steps: Vec<Step>,               // native steps in order, from the codec
    pub after: AfterImage,              // what the readback must show
}

pub enum Receipt {
    Rest { transaction: u64, queue: Vec<QueueReceipt>, commit_sent: bool, at: Option<u64> },
    Tmsh { submit_sent: bool },
    Declaration { task: String },
    WafBulk { task: String, sent: bool },
    Apply { owner: ObjectRef, task: Option<String>, active_before: Option<Revision>, sent: bool, at: Option<u64> },
    Merge { objects: Vec<ObjectRef>, sent: bool },
    Single { step: usize, sent: bool },
}

pub enum Outcome {
    Committed { attempt: AttemptId, readback: Evidence }, // by this run, maybe by an earlier attempt
    Satisfied { readback: Evidence },       // the desired state is there, but this run did not make it
    NotCommitted { proof: Proof, cause: Problem }, // nothing took effect: not sent, revoked or stale
    Refused { step: Option<usize>, problem: Problem }, // the device examined the change and refused it
    LostRace { winner: AttemptId },          // the fence has an attempt of a different run
    InDoubt { receipt: Receipt, next_check: SystemTime }, // a wall clock, so the journal keeps it
}

pub trait Transactions {                  // in the adaptor; execution calls it for each attempt
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem>; // pure
    fn lock(&self, key: &LockKey, token: Token) -> Result<(), Problem>;   // lock-<key> and held-<key>-…
    fn renew(&self, key: &LockKey, token: Token) -> Result<(), Problem>;  // checks its own held object
    fn unlock(&self, key: &LockKey, token: Token) -> Result<(), Problem>;
    fn stage(&self, unit: &Unit) -> Result<(), Problem>;              // idempotent
    fn submit(&self, unit: &Unit, attempt: AttemptId) -> Outcome;     // validates, then commits, one time
    fn resolve(&self, unit: &Unit, attempt: &Attempt) -> Outcome;     // never sends a change
    fn revoke(&self, unit: &Unit, attempt: &Attempt) -> Result<(), Problem>; // the old attempt cannot commit
    fn release(&self, unit: &Unit) -> Result<(), Problem>;            // fence and staged content
}
```

- **A unit** is the atomic group of one device, one path and one principal. The planner makes a change set. `units` divides it into units in the order of the links, as [one object across drivers](#one-object-across-drivers) says, and gives each unit its guarantee. The preview shows each unit, its guarantee and its fence.
- **An attempt** is one try to commit one unit. The [execution journal](execution-contracts.md#delivery-and-recovery) records the attempt before the driver sends anything, and records each receipt immediately.
- **A receipt** is what the driver knows. For REST, it is the transaction ID, the receipt of each queued step and the time of the commit. For tmsh, it is only if the `submit` line was sent.
- **One port.** `Transactions` is the one port between execution and the adaptor. Each native step of a lock, a stage, a validation, a commit, a revocation and a release is in a codec, so execution never names a driver. Its wire form, for a remote worker, is the [authority backend](execution-contracts.md#public-ports).
- **Private.** `Unit`, `CommitPath` and `Receipt` are private to the adaptor, execution and the journal. The public `Outcome` has the same variants, but its `InDoubt` carries the run and an opaque attempt reference, not the receipt.
- **An outcome** is the result of a submission or of a resolution. `InDoubt` is a normal outcome, not an error. This is the one outcome model: each result of a worker and each wire form maps to it, as the [execution contract](execution-contracts.md#one-outcome) says.
- **The winner of the same run.** Two attempts of one run with the same fence can both be in the store, as the [execution contract](execution-contracts.md#delivery-and-recovery) permits. When the fence names an earlier attempt of the same run, the outcome is `Committed` with that attempt, and the later attempt is revoked. `LostRace` is only for a winner of a different run.

#### A REST commit without a reply

`recover` reads the transaction by the ID in the journal, and never sends the commit again.

| The transaction | What `recover` does | Outcome |
|---|---|---|
| `COMPLETED` | Reads the fence and the objects | `Committed` |
| `FAILED` | Reads the fence | `Refused`, or `LostRace` |
| `STARTED` or `UPDATING`, and its queue has the fence of this attempt | Deletes the transaction, then reads the fence | `NotCommitted` with the proof `revoked`. With the fence, `Committed`. |
| `STARTED` or `UPDATING`, with another queue | Deletes nothing | `InDoubt` |
| `VALIDATING`, `COMMITTING` or another state, or no answer | Waits | `InDoubt` |
| A refusal, because another account made it | Waits | `InDoubt` |
| Not found, and the service has the path | Reads the fence | With the fence, `Committed`. Without it, `InDoubt` until 420 s after the commit was sent, then `NotCommitted` with the proof `revoked`. |

- **The fence is read last.** A commit can end just before the transaction goes. An absent fence is proof only in a partition that the account sees.
- **Not found needs time.** A restart of the REST service can hide a commit that still runs. The idle limit of 120 s and the execution limit of 300 s together exclude this. While the service starts, a 404 with the text `URI path … not registered` says nothing about the transaction, the fence or an object, so it is not `Not found`. The text `Public URI path not registered` means the same for a path that every device has, such as `/tm/sys` and `/tm/transaction`. For the path of a module it can also mean that the module is not provisioned. Then the object is not known, and never absent. To a request without a `Content-Type`, the service gives a 404 with an empty body in place of this text, and the path of the request decides in the same way. An empty 404 thus never says that something is absent. A journal without the time of the commit stays in doubt.
- **The run ends.** After this proof, the run is `not-committed` and removes what its earlier units made before the switch, such as the draft of a policy. It does not make a new attempt. The program can run the change again.
- **A unit without a fence stays in doubt.** Nothing shows that the open transaction is its own, or that a commit did not end first.

#### Fences

A fence is a data group in the partition of the unit. It has one record: the attempt ID. A unit has one fence for each conflict key in its footprint. It creates each fence as its first step, in the same native transaction as its change.

- **The name comes from the physical scope.** The conflict key of a write is the canonical object that the device stores, not the edit. A write of one pool member and a write of the whole pool have the same key: the pool. A rule of a firewall policy has the key of the policy. The fence name comes from the key and the digest of the baseline of the whole scope, with each subcollection. Thus two writers whose operations overlap make the same fence, also when one edits a part and the other the whole object. Before the keys are made, the footprint includes each alias, each object that a codec writes whole, each field that changes with another, the owner of each apply cycle, and each side effect. Where a path cannot protect a narrower footprint, the key is the whole authority. An object that does not exist yet has a key too, with its own epoch of absence.
- **At most one attempt commits.** Each attempt with the same key and baseline uses the same fence name. The device refuses each attempt after the first that commits, and changes nothing. This is true across drivers, agents and connections.
- **A new attempt is safe without proof.** The [execution contract](execution-contracts.md#leases-claims-and-fences) permits a new attempt only when a late commit of the old one is excluded. The fence gives this for the same baseline: if the old attempt commits late, the new one fails, or the opposite. The record then tells which attempt won.
- **A new baseline is a new attempt, never a rebase.** When the baseline changed after admission, for example because an operator disabled a member, the name of the fence changes too. Thus the fence no longer stops the old attempt. Before the new attempt, execution revokes the old one with `Transactions::revoke`: the codec deletes the REST transaction of the old attempt, or confirms that its tmsh session closed before `submit`. Execution records the revocation in the store. Only then does a new qualification start. It reads the whole physical projection again, keeps the fields that the program does not manage, and checks the native route and the effect bounds again.
  - A change is material when the managed fields, the footprint, the guarantee or the inverse of the preview change. A field that the program does not manage, such as the state of a member that an operator disabled, is not material: the new attempt keeps it.
  - A material change needs a new approval. The run ends with `NotCommitted` and the cause `StaleError`, with the new preview. Nothing of the unit took effect. The program submits the new preview.
  - A change that is not material continues the run with the new attempt. The journal records the revocation and the new baseline, and no new approval is necessary.
- **Qualification compares the whole projection that the codec writes.** A generation that moved is not a conflict alone: a change of an [operational field](application-schema.md#field-classes) also raises it. Qualification refuses when a field that the codec writes changed, not only a managed field. Such a refusal sends nothing, and the run continues as for a new baseline. A field that the codec does not write stays as the device has it.
- **Reads that qualification needs.** A child, such as a profile, follows a change of a field that it does not set in its parent, and its own generation does not change. A destination depends on its route domain and the default of its partition. The baseline holds the generations of these dependencies. They are not in the footprint, so no fence protects them. The adaptor reads them again immediately before the commit, and the preview shows the remaining interval as the weaker guarantee.
- **A writer that does not use fences** is not stopped, because the device has no conditional write. The adaptor reads the baseline immediately before the commit. The preview shows the remaining interval, as the exclusive footprint policy says.
- **A token** is a fence that a step deletes. A stage that must follow another stage deletes the token of that stage in its transaction. Thus a stage cannot run two times, and cannot run before the stage it needs.
- **Removal.** A later unit removes a fence only after it revoked every attempt that could submit with it, and when its baseline cannot be used again. Fences are not drift and are not adopted. A recovery removes the fences of a run when each of these is true:
  - The run has a final state, so each of its own attempts is settled. This is the same for `Committed`, `Satisfied`, `NotCommitted`, `Refused`, `LostRace` and `Stopped`. A run that is in doubt or prepared keeps its fences, unless a person [closed](execution-contracts.md) it.
  - No draft of the run is still to be removed.
  - 300 s passed since its last unit committed. Thus no transaction that another program built on the same baseline can still commit.

  It removes only the fences of the units that this run committed. After a lost race, the fence on the device is of the winner, and stays for the recovery of the winner. For a run whose journal does not have the time of the commit, the 300 s start at the first recovery that finds it.
- **Roles.** A manager and an iRule manager can create data groups. An application editor and an operator cannot. For them, the provider makes a fence data group in the prepare plan, and the unit adds a record to it. Whether a record that exists makes the transaction fail is not tested yet. An operator has no fence, so its units have the guarantee `PerStep`.
- **Proof before the code uses fences.** Test each case in the lab: an operator disables a member during a write of the whole pool; a parent changes after a child was qualified; an old and a new attempt of the same key at the same time; a late submit of an old attempt after its fence was removed.

#### Staging by digest

A unit holds only small steps. Content that is large or that has line breaks goes first to new objects, each named by the digest of its content: iRules, scripts, iFiles, data group files and policies. Then the unit changes the references to them.

- Staging is idempotent. A new object that nothing refers to has no effect on traffic.
- tmsh can then switch an iRule in a `cli transaction`, which cannot hold its body. The body goes in a merge before.
- A merge stages only new names. `qualify` refuses a merge into an object that exists with different content, because that is a change without a fence.
- Rollback is a switch back. The old object stays until the window of the release closes.

#### Commit and resolution in each driver

| Path | Submit | Lost reply or lost connection | Resolution |
|---|---|---|---|
| REST transaction | Begin, record the ID, queue the fence and then the steps, check the queue, validate if the preview needs it, commit one time | The commit is possibly applied | Read the transaction with any token of the principal. Completed: read back. Failed: refused. Not found: read the fence. |
| tmsh `cli transaction` | One session with the fence and the steps, and no `submit`. If tmsh took each line, a second session with the same lines and the `submit`, as input. | In doubt if the `submit` line was sent, else not committed | Read the fence of each unit in a new session. A refusal of the `submit` is `refused` only if the device has no fence and no change of the run. |
| Merge | Content staged by digest, or the merge of an administrator in an exclusive footprint | In doubt | Read back the objects of the merge. With the guarantee `Atomic`, there is no fence. |
| Single command | Only for steps outside transactions, such as save or an artefact | In doubt | Read back |
| Declarative API | One declaration, answered in the same exchange | In doubt, also after an HTTP 5xx reply | Read back. The declared state means satisfied, because it does not show who made it. |
| WAF bulk task | Read the stored revision of the policy, then send every request for the policy in one bulk task | In doubt | Read the task by its ID: completed means committed, failure means refused. Then read back. The driver deletes the task after this. |
| Apply | Record the request and the active revision, then start the apply | In doubt. Never sent again. | The task of the apply, or another record that names the attempt, means applied. A higher active revision alone means only that some apply ran: the attempt stays unresolved. Then read back. |

**A validation is not proof of no effect.** A tmsh unit that validates and does not submit has no effect only when each command in it waits for `submit`. Without that proof, `qualify` treats the validation as an effect.

**Resolution order.** `resolve` never sends a change. It uses the evidence in this order:

1. The state of the native receipt, if the device still has it.
2. The fence. The attempt ID of this attempt means committed. A different ID means `LostRace`.
3. If the fence is absent: a new attempt with the same fence is safe. Until then, the outcome stays `InDoubt`, with the next check after the execution limit of the path.
4. The readback of the after-image. `Committed` always needs it.

**Reconnection.** The transport gives the delivery of each exchange. The driver sends a read again, and an exchange that was not sent. Every other decision is in the adaptor and execution:

- A read that failed goes again on the new connection.
- A REST transaction that was not committed continues with a new token, if it is in its idle limit. Otherwise execution starts a new attempt.
- A tmsh transaction whose connection closed before `submit` is gone. Execution starts a new attempt, in a new session.
- A commit or a `submit` that was possibly delivered never goes again. It goes to `resolve`.

#### Audit after recovery

After a recovery, the adaptor audits the change with a readback. A recovery is a new connection, a `resolve`, a second try of a prepare step, or a new coordinator. The audit shows that the commit did what the plan said, and nothing more or less. The fence tells who committed. The audit tells what the device now holds.

**Three separate questions.** An HTTP status is evidence of the exchange only. An effect can be uncertain also with a status. And an after-image that is equal shows that the desired state is there now, not that this attempt made it. Thus the outcome keeps three answers apart, each with its own durable status that a host can read:

| Question | Evidence |
|---|---|
| What happened to each exchange? | The delivery of each native exchange, the queue and the commit included, with the attempt and its deadline |
| Which attempt took effect? | A native receipt that names the attempt, a fence that committed with it, or proof that it had no effect. Without one of them, the attempt stays unresolved. |
| What is true now? | A fresh read, with its scope and the domain of its revisions, compared with the baseline and the after-image |

A commit that was verified can drift later. A state that converged can have an attempt that is not attributed. An object that another writer made, equal to the plan, satisfies the desired state, but this run does not own it and cannot delete it in an inverse.

**The generation of the commit.** A transaction gives one generation to each object that it changes, the fence included, through REST and tmsh. The lab showed this for pools and a data group, in one incarnation of the device. A generation is compared only within one incarnation, one family of objects and the fields that it covers. A later generation shows that a revision moved, not the values between two reads. A delete, a cascade, a value that changed and changed back, and a field that cannot be read need their own evidence. Within these limits, the generation of the fence identifies the commit:

- An object of the unit with the generation of the fence was changed by this commit.
- An object with a higher generation was changed later, by this or another writer.
- An object of the unit with a lower generation was not changed by this commit.

**A boot into another volume.** A boot needs a connection with `with_reboot_writer`, which names the one program that reboots the device. The device cannot enforce this, so the name is a promise of the program.

- The reviewed evidence has the base MAC address, the boot instance, both releases, the default volume and the licence eligibility of the target. The SDK reads it again just before the one command.
- After an acknowledgement the commit waits until the target volume runs in a new boot instance, for the time of the call or 30 minutes. After a lost reply the run is in doubt, and a recovery ends as satisfied when the target runs. The command is never sent again.
- A run stays in doubt when the device comes back on the old volume, or when another appliance answers. A person must then look at the device.
- The other volume can have other accounts, another host key and another certificate. Open the adaptor again with them and with the same writer name and journal.

**A restore of the device.** The device does not report a restore, and generations and fences can go back with the configuration. Thus the generation alone is no proof. The guarantee is about content: an old baseline never writes over a value that the restore changed.

- A loaded transaction, a stored preview and a revert compare the fresh read with the content of their baseline, and stop as `stale` when it differs.
- A request ID of a run that committed is refused with `bigip.request.reused` when a fresh read still gives the baseline and the fence name of that run. This includes a change without a fence, such as a new iRule over tmsh. It does not include a run whose steps have no common transaction, or a change of secrets only, because a read does not show it. `find_run` and the outcome of a run read only the journal, so they tell what the run did, not what the device has now.
- A run in doubt is not sent again. Over tmsh it stays in doubt. Over REST it ends as not committed when its transaction can no longer take effect, although a restore can also be the cause.
- When a restore gives precisely the content and the revision of a baseline, the core does not see it. The baseline is then true, and the change goes on.
- No test covers a restore in the time between the last read and the commit. Do not restore a device while a run is active.

**Three images.** For each field in the footprint of the unit, the audit compares the baseline, the after-image of the plan, and the current value. It reads on a new connection, through a driver that can read every field, and it does not use a cache.

| Receipt and fence | Current values | Verdict |
|---|---|---|
| Committed by this attempt | The after-image, at the generation of the fence | `Committed`, audited |
| Committed by this attempt | Some fields changed later, at a higher generation | `Committed`, audited, with the later changes reported as drift |
| Committed by this attempt | A field of the unit is not the after-image at the generation of the fence | `IntegrityError`, with the audit. The run stops. |
| Not committed, with proof | The baseline | `NotCommitted`, audited. A new attempt is safe. |
| Not committed, with proof | The after-image | `Satisfied`: the desired state is there, but this run did not make it. It is not an error. The run owns nothing, so an inverse does not delete it. |
| An earlier attempt of the same run | Any | `Committed` with that attempt, audited as above |
| An attempt of a different run | Any | `LostRace`, with an audit of the winner |
| No fence on this path | The after-image | `Committed` by readback only. The audit records the weaker evidence. |
| No fence on this path | Any other value | `InDoubtError`, with the audit |

**A create without a fence.** An object with the name of the create is not proof that this run made it. The audit also compares each field that the create set. A field with another value gives `InDoubtError`, or `NotCommitted` when the change did not go. The audit gives the standing `another-form` to a value that the readback shows in another form, such as another spelling of an address, and `not-proven` to a field that it cannot show, such as a secret. Neither stops the verdict by readback, if the readback shows at least one field that the create set. If it shows none, the attempt stays in doubt. Neither is enough for `Satisfied`. GUI forms and ZoneRunner settle a lost create in the same way.

**What else a virtual transaction audits.**

- Each staged object exists, with the digest of its content.
- Each apply: the active revision is at least the receipt; a WAF copy is active and not modified.
- The effects of the switch, such as the profile that the device adds for a WAF policy.
- The `held` objects of the unit and its lock are gone, and the fence is there.

**The record.** An `Audit` holds the unit, the attempt, the verdict, the driver and revision of the read, and for each field the three values and the generation. The journal keeps it as evidence. The outcome gives it to the program, and `InDoubtError` and `IntegrityError` carry it.

**The policy.** `audit: on-recovery` is the default and the minimum: every recovery gives an audit. `audit: always` also audits a commit with no failure. A release can ask for `always` for a change with an effect that it must prove, such as a security policy.

#### Across units and devices

A change set with more than one unit uses a [virtual transaction](#virtual-transactions) on one device, and an [estate transaction](#estate-transactions) across devices. Configuration sync and save are separate steps after the readback, never a part of a unit. A unit of a partition role saves only its partition.

#### Changes to the code

- `ensure` in `appliance.rs` needs an ETag, which 21.1.0.4 does not give, so it refuses each write as unprotected. It changes to a fence, with the generation as the baseline revision.
- `Writer::transaction` gives no receipt and has no fence. It becomes the tmsh codec of a unit, and returns an outcome.
- The REST driver already reads the state after a possibly delivered commit, and never sends the commit again. A "not found" goes to the fence, not to "not committed".
- The `asm` codec refuses a WAF request with a transaction ID, because the device ignores the ID and applies the request at once.
- `VirtualTransaction` in `bigip-orchestrator` becomes the [estate transaction](#estate-transactions) in `execution`: a prepare on each device, a durable decision, then the switches.

### Virtual transactions

The adaptor shows one transaction for one device, across all its drivers and all its apply cycles. The program edits objects as in a draft and commits one time. It does not name a driver, a native transaction, a staging step or an apply.

```rust
use bigip_control::blocking::Adaptor;                 // the sync form; the async form is at the root
let device = adaptor.device("east-a")?;
let mut tx = device.transaction();                     // one device, all drivers; no I/O
tx.edit(&waf_policy, |p| p.urls().push(url))?;         // WAF service
tx.edit(&access_profile, |a| a.set_timeout(600))?;     // access cycle
tx.edit(&virtual_server, |v| v.set_pool(green))?;      // configuration database
let prepared = tx.prepare()?;      // stage, apply the staged copies, lock; no effect on traffic
prepared.preview();                // the switch, the staged objects, the guarantee
let outcome = prepared.commit()?;  // one native transaction: the commit point
// before commit: prepared.stop() removes the staged objects and the locks
// after commit: outcome.revert() is a new transaction that switches back
```

#### Edit through the transaction

A transaction is a [draft](#drafts) that is bound to one device. `view.draft()` stays for an archive, and for a plan without a device.

```python
from bigip_control.security import firewall as fw

async with device.transaction() as tx:          # an exception discards the draft; nothing is sent
    clients = tx.add(fw.AddressListSpec("/Common/dns-clients", addresses=[ip_network("10.1.0.0/16")]))
    rule = tx.edit(view.security.firewall.policies["/Common/edge"].rules["allow-dns"])
    rule.update(source=fw.Source(address_lists=[clients]))
    vs = tx.edit(view.ltm.virtuals["/Common/dns"])
    vs.destination = ltm.Destination(ip_address("1.1.1.1"), port=53, route_domain=0,
                                     folder=view.partitions["/Common"])
    for edit in tx:              # the edits, with the value before each; no I/O
        print(edit)
    await tx.load()              # reads the baseline of the footprint
    preview = tx.preview()       # pure: plans and encodes; no I/O
    for step in preview:
        print(step.phase, step.route, step.native)
    outcome = await tx.commit()  # submits this preview, then waits for the run
```

- **The handle comes from the transaction.** `tx.edit(object)` gives a handle with a setter for each field and link. `tx.edit` also accepts a typed key, such as `ltm.Virtual.key("/Common/dns")`, without a loaded view. Then `tx.load()` reads the baseline of each object that the edits name, and `preview` gives a requirement for each one that is not read yet. The object in the view does not change. `update(**fields)` sets more than one field, and the catalogue checks them together. Each binding gives the setters in its own style, as the [object model](object-model.md#in-each-language) says. In Rust, `edit` takes a closure that gets the typed handle, with a setter for each field, as in the example above. For a kind that was not known when the program was compiled, the generic form is the draft edit `set(object, path, value)`.
- **No current transaction.** A setter on an object of the view does not find an open transaction by itself. With two transactions, such as one for each device, the object cannot know which one to use. Async tasks share threads, so a value for each thread is not correct. Go, Rust and C have no natural form for it. And a view that changes is not a snapshot.
- **An edit does no I/O.** Thus a setter is synchronous also in an async API. An edit that the catalogue refuses fails on its line: a field that the kind does not have, a value of the wrong type, or an observe-only kind. `tx.check()` gives every reason why the end result is not valid.
- **The block does not commit.** A commit is an operation that is never sent again, and it can end in doubt. Thus the program calls `commit` and handles its errors. A block that ends before a submit discards the draft. After a submit, the end of the block only stops the wait, and the run continues, as [sync and async calls](#sync-and-async-calls) say.

#### What the planner adds

The program says what the result is. The planner adds each step that the device needs for it. These two examples are a proposal. Test each rule in the lab before the code uses it.

| Edit | What the planner and the preview add |
|---|---|
| The source of a firewall rule names a new address list | Create the list before the rule. The preview names each context that enforces the policy. The codec writes the rule in one request or one tmsh command. The readback waits until the firewall has compiled the change. `qualify` refuses when another writer has changes that are not compiled. |
| The destination of a virtual server | Find the virtual address in the folder and the route domain, or record that the device makes it, as an [effect of the switch](#each-kind-in-the-switch). `check` reports another virtual server with the same address, port and protocol, and a route domain that the partition cannot use. The preview gives the traffic group of the address, and the old virtual address if nothing else uses it. A delete of the old address is a separate edit. |

A destination has a folder because it is a link to a virtual address, with a port.

#### See the preview

- A preview does not change. An edit after `tx.preview()` does not change it. Call `preview` again to see the edit.
- A value that comes from an earlier step, or a secret, shows as a typed placeholder. The placeholder names its source and its permitted bounds.
- `for edit in tx` gives the edits as the program made them: the object, the path, the value before and the value after. It does no I/O.
- `tx.load()` reads the baseline of the footprint: each object that the edits name, and each object that a codec widens the write to. It is `load`, bound to the transaction.
- `tx.preview()` calls the planner and the codecs, and does no I/O. It is the [preview](#writes), with its stored form and its digest. An input that is not read yet is a requirement in the preview, and `tx.load()` reads it. `preview` is the one name of this pure step in every layer and binding.
- Each step of the preview gives:
  - its phase: prepare, switch or finish
  - the semantic operation of the planner
  - the route, as an opaque ID, and the native form from the codec, for display only: the REST method, path and body, or the tmsh command. It is redacted, a secret shows as its token, and a program never matches on it.
  - the footprint, the apply cycle and the guarantee.
  - its purpose: read evidence, validate, stage, submit, poll or verify. An effect of the device without a command of its own, such as an automatic AFM deploy, is a step too.
  - the steps that it depends on. Steps without a dependency between them can run at the same time.
- Before the route is selected, a step shows the routes that are possible, or the capability or evidence that is missing. Qualification selects the route and fixes the native forms.
- `tx.qualify()` reads the footprint again, and checks the capability, the baseline, the route and the expiry. If a baseline changed, it gives `StaleError` with the new preview, and nothing is sent.
- **Steps without an inverse.** `preview.irreversible` lists each step that has no inverse, with its target and the reason. Examples are a delete whose fields a create cannot give back, a secret write when no record gives the secret that it replaces, and a change of a field that has no value now and no default in the catalogue. When the revert of a change needs an operation without a capability record, `preview.warnings` says so. `submit` refuses such a plan with `InvalidError` (`bigip.qualify.irreversible`) until the program calls `tx.accept_irreversible()`, and nothing is sent. `tx.forbid_irreversible()` refuses such steps also after an accept (`bigip.call.irreversible`). In Rust, `Call::forbid_irreversible()` does the same for each transaction that the call runs. `outcome.revert()` uses the same rule, with `outcome.accept_irreversible()` and `outcome.forbid_irreversible()`. An estate stage refuses before its first device commits.
- **A second revert.** A revert that ended with the proof that it changed nothing, such as after a change of another writer or after a refusal of its native transaction, can run again, as a new run. A revert that committed, that has no result yet, or that changed a part keeps its run. If the device is different now, `outcome.revert()` then stops with `ConflictError` (`bigip.request.reused`), and the message names that run and says what to do.
- **An entry that is gone.** A revert removes what its run made. If the device no longer shows one of these objects or entries under its name, the revert puts back the rest, and `run.status()` of the revert has the cause `bigip.revert.gone`, `StaleError`, with each name. The state is still `committed`, or `satisfied` when nothing was left to do. Another writer removed the entry, or BIG-IP keeps it under a name in another form, and then it stays on the device. An object stands for its entries.
- `tx.submit(approval)` qualifies the preview, admits it with the request ID of the transaction, and returns the handle of the run without a wait. Without a preview, `submit` first loads and previews.
- **The request ID.** `device.transaction(request_id=…)` takes the request ID, or makes one. `tx.request_id` gives it before the submit, so the program can store it first. A second submit with the same ID and the same preview gives the same run and sends nothing again. With a different preview, it gives `ConflictError`.
- **The owner.** `device.transaction(owner=…)` changes objects for that owner. `device.adopt(keys, owner=…, managed=…, actor=…, approval=…, expected=view)` records an [ownership claim](naming.md#adoption) of each object in the journal, with its live revision, and changes no field. With `expected`, each object must be as the review read it, else `StaleError` (`bigip.adopt.changed`). The claims of all keys are written, or none. `device.claims(keys)` reads them, and `device.relinquish(keys, owner=…, actor=…, approval=…)` ends them and leaves each object in place, but not while a run that is not final changes it. `load` and `qualify` read the claim of each object that the edits change. A change of a field that is not in a non-empty `managed` list is a blocker, `ConflictError` (`bigip.ownership.unmanaged`). The revert of a run can delete an object that the run made under such a list. A claim of another owner is a blocker of the preview, `ConflictError` (`bigip.ownership.other`), and a transaction without an owner can change only objects without a claim.
- **The approval.** `submit` takes an approval when the policy of the executor needs one. The local executor of the convenient API needs none: the call to `submit` approves the preview. A host can bind an executor whose policy needs an approval, and a `submit` without it gives `DeniedError`.
- **One surface.** The transaction is the surface for a program. The [`ChangeExecutor`](api/adaptor.md#the-executor-port-of-a-host) is the port of execution behind it, and the form that a host uses across processes. The convenient API binds a local executor with the local journal.
- `tx.commit()` is `submit`, then `run.outcome()`.
- `tx.prepare()` is a submit that stops before the switch, for a program that holds the switch, as in the first example. It stages and locks, so it needs admission as a submit does.
- `run.history()` gives each step that the driver sent, with the same step IDs as the preview: its delivery, its receipt, its readback and its state now. A run that continues after a restart shows which steps it did and which it holds.

#### Errors of a commit

| When | Error | State of the device |
|---|---|---|
| `check` or `qualify` refuses | `InvalidError`, `UnsupportedError`, `DeniedError` | Nothing sent |
| The baseline changed after the preview, before admission | `StaleError`, with the new preview | Nothing sent |
| The baseline changed after admission, with a [material change](#fences) | `StaleError`, with the new preview. The outcome is `NotCommitted`. | Nothing of the unit took effect. The run ended. |
| The baseline changed after admission, without a material change | None | The run continues with a new attempt |
| The program cancels the wait, or the wait times out | The cancellation or timeout of the language, or `CancelledError` with the field `run` where the language has none. `tx.run` has the handle. | The run continues. `run.status()` gives its outcome. Before admission, nothing was sent. |
| A stage, an apply or a validation fails | The error of the step | The adaptor removed what it staged |
| The device refuses the switch | `RefusedError`, with the step | Not applied. The adaptor removed what it staged. |
| The switch was possibly applied | `InDoubtError`, with the field `run` | Unknown. The journal holds the receipt, and `run.outcome()` resolves it later from the fence. |

The [errors](errors.md#one-taxonomy) page gives each class, and its form in each language.

#### The commit point is a switch

A device has one atomic operation: a native transaction in its configuration database, through REST or tmsh. Both drivers write the same database. Thus the adaptor puts each change that traffic can see into one switch, and it makes the rest before the switch, under new names that no traffic uses.

```text
prepare ──────────────────────────────► switch ─────────► finish
take locks                              one native        release locks
stage new objects by digest             transaction:      remove old copies
apply the staged copies                 validate, consume after the window
                                        locks, fence,     save, sync
                                        references
no effect on traffic                    commit point      no effect on traffic
```

- **Before the switch**, the transaction has no effect on traffic, except an `in-place` cycle, which has its own phase. Execution takes the locks first. An abort removes the staged objects. A failure of a stage or an apply is an abort, not a partial change.
- **The validation** is in the switch transaction, just before its commit, because a REST transaction has an idle limit. A validation that fails is a refusal of the switch, with no effect.
- **The switch** holds the lock checks, the fence and every change of a reference or a field that traffic uses. Each step of the switch is in the codec of one driver. The adaptor uses REST when it can carry every step, and tmsh when a step exists only in tmsh. A step that neither driver can carry in a transaction is staged as a new object.
- **After the switch**, the old objects stay until the release window closes. A revert switches back to them.

#### Each kind in the switch

The catalogue gives, for each kind, how the adaptor changes it. A kind is in the switch, staged as a copy, or changed in place.

| Kind | How the adaptor changes it | Facts from the lab |
|---|---|---|
| Objects of the configuration database: virtual servers, pools, profiles, data groups, `sys db` | In the switch | One transaction holds changes of several modules |
| iRule, script and other bodies with line breaks | Staged by digest, through merge or REST; the switch changes the reference | tmsh cannot hold a body in a transaction |
| LTM policy | Staged: create the draft, then publish, as two steps; the switch attaches it. A publish of a draft that exists can be in the switch, also when traffic uses the published policy, so the name stays. | A create of a draft with rules and its publish in one transaction fail with `01070712`. A change of the rules of a draft that exists can go with the publish. A publish of a draft that exists joined a fenced switch on 21.1.0.4. |
| Advanced WAF policy | Staged as a copy by digest, then applied while not attached; the switch changes the LTM policy that refers to it | A WAF request ignores the transaction ID. The attach of a policy that was never applied makes the device apply it, with all its stored changes. |
| Access profile and its policy | In place: the store and the apply come before the switch. As a choice, staged as a copy by digest and applied as its own step; the switch changes the profile of the virtual server | A profile that was never applied can be attached. An apply in the transaction that creates the profile does not clear the marker. |
| File, certificate and key | Staged by digest through [file transfer](#files-and-artefacts); the switch changes the reference | |

**Copy or in place.** A WAF policy keeps learning data, and an access profile keeps its sessions. A copy has none of these. A switch to a copy of an access profile, and its revert, end each open session of a profile with the scope `profile` or `virtual-server`, so the users log in again. A change in place keeps the open sessions with each scope, and they continue on the policy that they started with (LAB-79, LAB-93). The preview shows this effect on the unit of the virtual server. Thus the catalogue gives each cycle an activation setting, and an application can override it:

**A limit of a WAF copy.** The SDK refuses a WAF change through a copy in a device group with `asm-sync` enabled. `bigip-control-v3` and earlier do not refuse it, and the other unit can then serve the copy with default values after a failover. The list below gives the cause.

- `copy`: the default for a WAF policy that is attached to traffic. The change is atomic at the switch, and a revert is a switch back.
- `in-place`: the default for an access profile and for the firewall. The store and the apply are outside the switch, in an [exclusive footprint](execution-contracts.md#leases-claims-and-fences). The preview shows the weaker guarantee and the step where the change goes into effect. A revert restores the stored values and applies again. The revert of a run with the choice `in-place` also goes in place, for the same object and with no copy. It takes the choice from the edits in the journal, which runs of `bigip-control-v3` have too.
- **The override.** The program sets the activation for one owner with `tx.activation(key, "in-place")` or `tx.activation(key, "copy")`, and each binding has the same method. The journal keeps it with the edits, so a recovery plans the same units. The preview lists each owner that traffic uses and that changes in place in `in_place`, and marks the unit that puts the change into effect. An owner of a kind without a choice is a blocker.
  - A copy of an access profile goes through REST. With tmsh alone, the choice `copy` is a blocker (`bigip.copy.driver`). The profile must be directly in its partition. For a profile in a folder below it, the choice `copy` is a blocker (`bigip.activation.kind`).
  - After a switch to a copy, traffic uses the copy. A change that names the original is compared with the copy: when the copy already has the state, the plan is empty. Another change is a blocker (`bigip.copy.superseded`) with the name of the copy, and the next change names the copy. The `actions` of a rule, and a profile that a change adds to a virtual server, can name the original too: the plan keeps the copy that is there, with the warning `bigip.copy.kept`. A requirement that names the original is true for the copy. A revert writes the names as they were.
  - A revert of a switch to a copy gives traffic back to the object that it used before, and `current` names that object again. The copy stays, without traffic. The fields that the run changed have their earlier values in the original, or get them again before the switch. When a later change has replaced the copy, the revert stops with `bigip.revert.copy`: revert the later run first.
  - For a WAF policy, a copy is the default, so this applies after the first change of an attached policy. A program that repeats a change by the old name gets an empty plan while the values are equal, and the blocker when it asks for a new value. It then uses the name that the blocker gives, which is also the record `current` of the generations.
  - A program that must keep the name of the original can call `tx.follow_copies()` before the load. The edits of a WAF policy or an access profile then go to its present copy, and the preview says so with the warning `bigip.copy.followed`. The option is off by default and has no effect on a typed workload. `device.present_copy(call, &original)` gives the key of the copy and a digest of its state, or nothing when there is no copy.
  - A WAF policy does not change through a copy where a device group has `asm-sync` enabled. The preview has the blocker `bigip.copy.synchronised`, which names the group, and nothing is sent. Each unit gives its copy its own name, and the WAF synchronisation of BIG-IP replaces the WAF configuration of a unit with that of another one. In the lab on 21.1.0.4, the second unit then made its copy again with default values, because its LTM policy used the copy (one run). When the setting cannot be read, the blocker is `bigip.copy.sync-unread`. The check reads each device group that the device lists, also one that the device is not a member of. It reads the setting before the commit, so do not enable `asm-sync` later while traffic uses copies. A revert makes no copy, and is not refused. A change with `in-place` has the same limits: the blockers are `bigip.activation.synchronised` and `bigip.activation.sync-unread`.
  - **Why `in-place` is refused too.** A transaction writes one unit. With `asm-sync` enabled, BIG-IP did not carry such a change to the other unit within 45 s in the lab, and a manual ConfigSync carried it. In another run, the unit that changed loaded the old policy of the other one about 160 s after a commit that read back right, and only `/var/log/asm` shows it. A stage is refused too, because it changes one unit after another and BIG-IP can synchronise between them. A run where both units changed and kept the change is one observation, not a guarantee. A revert in place and the undo of a stage are not refused, also when `asm-sync` was enabled after the change, because without them a program could not take its change back. After such a revert, read the policy again on each unit when the synchronisation has ended.
  - The store and the apply run after admission, in the phase `in place` before the switch, and they have an effect on traffic.
  - An abort or a `stop` after the store started cannot remove the change. The run records what took effect. Only the inverse, a new store and apply of the old values, undoes it, and that inverse is a candidate until the lab proves it. A stage of an estate with the policy `revert` runs that inverse when a participant refuses after the decision, and also when the stage is aborted before the decision. With the policies `hold` and `retry`, the stage names each device that keeps the change, with its objects.

Neither is always right, so the choice is a qualified strategy, with its costs in the preview. A copy changes the native name that the users see. Thus a copy needs:

- **A durable relation** from the copy to the logical resource and to the attachment in effect, a rule for the names of its generations, and claims on every object that it affects.
- **The full cascade** of users up to an attachment that the switch can change: published names outside the device, iRules and policies that name it, children that inherit from it, and links that another team owns. A name in a SIEM or in an expression of an access policy is a published dependency, also without a link in the configuration. The cascade stops at the first user that the switch can retarget safely.
- **Enough coverage and authority.** Where the graph is incomplete, or the account cannot change a user, the plan blocks the copy, or offers `in-place` as a separately qualified strategy.
- **The state that a copy loses:** learning data, readiness of enforcement, sessions that exist, names that the device shows, and children that it shares.
- **Proof with the real principal.** The import or copy of a policy is qualified with the account of the tenant, because many tenant roles have no shell. A change of WAF inheritance is qualified for its effect on each child policy before the plan writes the parent.
- **Exposure only when ready.** A staged copy is on each member that serves, and verified there, before the switch exposes it. The previous copy stays through a verified drain and the rollback window.

**Names and records of copies.**

- A copy has the name `<name>_g<digest>`: the logical name, then `_g`, then the first 12 hexadecimal digits of the digest of the staged content. A stage of the same content gives the same name, so a stage is idempotent. The logical name is the name without this suffix, so names do not become longer with each generation.
- The data group `bigip_gen_<key>`, in the partition of the logical resource, records the generations. Its record `current` names the copy in effect, and its record `previous` names the copy before it. The switch changes the data group in the same native transaction as the reference. Thus the record and the traffic always agree, and each process and host finds the generation in effect.

**Inverses that are not proved.** A WAF document and a revision of the history are candidates for an inverse until a restore is proved. In the lab, an overwrite removed the parts that the document left out, and one reload changed the template that the GUI showed. A restore checks the template and signature versions, the inheritance from the parent, content that is not known, and the state at run time. A revert to a weaker mode of protection can need its own approval, also when the switch back is mechanical.

**What prepare checks for an apply cycle.** The adaptor applies each staged copy and reads back its active revision before the switch. For a WAF policy, it is active and not modified. For an access profile, the active generation is higher than the receipt. The marker "apply required" is not proof alone. `qualify` refuses a switch to an owner with stored changes that the plan did not make, because the attach would put them into effect.

**What the switch adds.** The device adds a profile for each WAF policy that it attaches, and a virtual server needs a web security profile for a WAF policy. The catalogue declares these as effects of the switch, so the readback expects them and does not report them as drift.

#### Locks

A prepare can take minutes. A WAF copy takes about 12 s to make and some seconds to apply. A native transaction has an idle limit of 120 s, so the prepare cannot be in it. A lock keeps other cooperating writers off the footprint between prepare and switch.

A lock is two data groups in the partition of the footprint, made in one transaction:

- `lock-<key>`: one for each conflict key, exclusive by name. Its records are the holder and the expiry.
- `held-<key>-<acquisition>`: the token of one acquisition. Each acquisition makes a new token, also when the same transaction takes the lock again. Thus a late switch of an old acquisition cannot use a token that a new acquisition made with the same name.

The receipt of an attempt, the fence of a conflict key and the token of an acquisition are three different identities. Each has its own ID.

| Operation | Native steps | Result when another writer holds the key |
|---|---|---|
| Acquire | Create `lock-<key>` and `held-<key>-<acquisition>` | The transaction fails, and nothing changes |
| Steal, after the expiry | Modify `lock-<key>`, delete `held-<key>-<old>`, create `held-<key>-<acquisition>` | Only one stealer succeeds |
| Switch | Delete `held-<key>-<acquisition>` and `lock-<key>`, create the fence, then the changes | A late switch after a steal fails, and nothing changes |
| Abort | Delete both, only with the token of this acquisition | An abort of an old acquisition fails, and nothing changes |

- The expiry gives liveness, not safety. A holder that is late never overwrites the stealer, because its switch needs its own `held` object.
- **Renewal.** From the first lock to the switch or the abort, execution renews each lock before its expiry, with `Transactions::renew`, which the codec encodes as a modify of `lock-<key>` that checks its own `held` object. This includes the time when a prepared transaction waits for the program, or for the decision of an estate. The renewal stops at the switch, at the abort, or at the hold limit of the prepared transaction, which the program sets, with the lease as the default. At the hold limit, execution aborts. A holder that fails loses the lock at the expiry. Thus the expiry can be short, and a long prepare keeps its lock.
- **Take over.** A run steals a lock 300 s after its expiry. A holder cannot renew its lock while the device works on one step, and the clocks of two programs can differ. The holder of a stolen lock can commit nothing, so the 300 s protect its work, not the device. A lock of an ended run in the same journal has no holder, so a run takes it at once.
- **A lock request without a reply.** The run ends, because nothing of its change was sent. The request can still take effect for 300 s, so the lock stays open in the journal. `recover` gives it up when it is there, and settles it after that time when it is not.
- The switch also creates the fence of the attempt, with the attempt ID. Thus `resolve` can tell "committed" from "stolen": after a commit the fence is there, and after a steal it is not.
- A tmsh switch can also check a record with `records delete { <tx> }` on one data group. REST has no such operation, so the adaptor uses the pair in both drivers.
- A role that cannot create data groups has no locks. Its transaction has the guarantee `PerStep`, and the preview shows this.
- **A token that is missing** is not proof of a steal. A cleanup, a restore of a UCS, a config sync, or an account that cannot see the partition can also remove it from view. The adaptor tells these apart before it acts.
- **Proof before the code uses locks.** Test how the lock, token and fence objects behave through config sync, save, a UCS restore, roles with fewer rights, and a new incarnation of the device.

#### Reconnection

- Each prepare step is idempotent: a stage has a digest name, and an apply has a receipt with its task ID, or a mark that names the attempt. After a lost connection, the adaptor resolves each apply by that receipt, as the [resolution](#commit-and-resolution-in-each-driver) of an apply says, and then continues. A higher active revision alone shows only that some apply ran.
- The switch follows the [resolution order](#commit-and-resolution-in-each-driver). The fence of the attempt shows a commit. A missing `held` object without the fence can show a steal, but it is not proof, as [a token that is missing](#locks) says.
- When the lock expires during a lost connection, execution first resolves a switch that was possibly sent. Then it takes the lock again, with a new acquisition token, and validates the switch again.
- After each recovery, the adaptor [audits](#audit-after-recovery) the prepare steps and the switch with a readback.

#### Long waits, deadlines and cancellation

Most of the time of a transaction is a wait for the device: a WAF copy and its apply, an access apply, the AFM compile, a draft and a publish. These rules apply to the sync and the async API.

- **A deadline for each phase.** The prepare, the switch and the finish each have a deadline. A single deadline for the whole commit can stop a WAF apply in the middle of the prepare. The preview gives the expected duration of each step from the [catalogue](#what-the-catalogue-declares), so the program can set the deadlines. These deadlines belong to the run, not to a wait.
- **Prepare in parallel.** The steps of the prepare that the planner finds independent run at the same time, such as a WAF copy for one policy, a copy of an access profile, and the upload of a file. They have no effect on traffic.
- **A cancellation stops a wait, not the run.** The run is in the core, so a cancelled wait does not stop an upload, a stage, an apply, a switch or a save. The journal keeps each receipt. `run.outcome()` continues the wait later, and another process finds the run with `adaptor.run(id)`.
- **Stop a run.** `run.stop()` asks the core to stop at the next safe point. Before the switch, it aborts: it removes what it staged and releases the locks. An apply that started completes on the device, on a staged copy that no traffic uses. After a possible submission, the core cannot undo it, and it records the outcome. The abort runs in the core, with its own deadline, so no cancellation of a language can stop it in the middle.
- **Clean up after a failure.** If the abort fails, or the process stops first, the staged objects have digest names, the locks expire, and the journal lists them. `adaptor.recover()`, or the next prepare of the same change, removes them. A stage with the same digest is idempotent, so this is safe.
- **Limits for each cycle.** The core admits the steps of each cycle up to its [limit](#what-the-catalogue-declares) on each device, and the steps after the limit wait. It does this for all callers of one process, so a program that starts ten commits at the same time does not overload the device.
  - mcpd writes the configuration one change at a time.
  - The AFM compile is for the whole device. Thus a second transaction of the same process that changes AFM waits for the first. Without this, `qualify` sees the pending compile of the first as a foreign change and refuses the second.
  - The WAF service has one bulk task for each policy. The limit of applies on one device is not tested yet.
  - An access apply has one owner, the profile.
  - Reads run in parallel.
- **One session for a tmsh transaction.** A `cli transaction` is in one tmsh shell. The tmsh driver gives a transaction its own session for the switch, or waits for the session. Two tasks never send commands to one shell at the same time. A REST transaction is an ID in a header, so other REST requests can run during it. It opens at the switch, not at the prepare, so its idle limit of 120 s applies only to the switch.

### Sync and async calls

The core is asynchronous only where it does I/O. Each binding gives an async API, a sync API or both, in the form of its language. This is decided now, because it sets the interface of a [driver that the user writes](#bindings) and the meaning of a cancellation. The drivers can move to async I/O later.

| Asynchronous: does I/O | Synchronous: no I/O |
|---|---|
| `Adaptor.open`, `load` and `tx.load`, `extend`, `scan`, `observe`, `qualify`, `submit`, `prepare`, `commit`, `run.outcome`, `run.status`, `run.stop`, `adaptor.run`, `adaptor.recover`, `outcome.revert`, the estate `snapshot` and `place`, `close`, each driver operation, each provider of the [public API](api/README.md#signature-conventions) | Access to a loaded view and `follow` within it, `adaptor.device`, `device.transaction`, `tx.edit` and each setter, `check`, `preview`, `units`, the planner, the codecs, the catalogue |

- **One meaning, from the core.** No binding makes its sync API from the async API of its language, such as an event loop in a thread. Thus there is one behaviour to test, and one meaning of a deadline and a cancellation.
- **Where a sync call waits.** In Python, Go, Ruby, Tcl, C and C++, a sync call waits in the blocking facade of the core, with the lock of the language released. The facade drives a bounded executor outside an existing runtime. In Java and Kotlin, a sync call waits on the future in Java, because a virtual thread in a native call cannot park. The [async calls](async-calls.md#java) page gives the detail.
- **The same names.** A sync and an async API have the same operations and the same errors. Only the return type is different.
- **Request, run and wait.** The program has a request ID before it submits, and the handle of a durable run after admission. A cancellation stops the wait at once, with the cancellation of the language, and the run continues in the core. `run.stop()` is the way to stop a run. When the deadline of a run passes after an effect was possibly delivered, the run is in doubt, and its wait gives `InDoubtError`. The [async calls](async-calls.md#rules-for-every-language) page gives the rules for each language.
- **A callback of the user**, such as a driver, a resolver or an estate function, has the form of its binding. Its registration says where the core can call it: the thread of the caller, the loop or dispatcher of the language, or any thread. A Tcl interpreter, a Ruby thread, an asyncio loop and the JVM each need their own place, so the core never calls a callback from its pool of threads unless the registration permits it. A sync call runs the callbacks that must run on its thread while it waits, and no other events of the language.
- **Until the drivers move.** The built-in drivers block now. The async API runs them on the bounded pool. A blocked driver keeps its place in the pool until it returns, also when its wait was cancelled. Thus the pool keeps room for status and recovery reads, and a full pool makes a caller wait, with a report of the back pressure. A driver moves to async I/O without a change of the API.

**The other repositories stay synchronous.** The async boundary is in the drivers of this repository. The packages in the [other repositories](#other-repositories) have no async API and no dependency on a runtime. Only this repository selects the executor of the facade.

| Repository | Rule |
|---|---|
| bigip-archive-rs | `bigip-archive` works on bytes in memory. The archive driver reads the file and calls it on the bounded pool, because a large archive takes much CPU time to decompress and decrypt. In a browser, a web worker does this work. The passphrase comes from a [secret resolver](secrets.md), not from a prompt of `bigip-archive-input`. |
| bigip-conf-tree-rs | The parser, the graph, the views and the drafts do no I/O. The driver parses a large configuration on the bounded pool. Views are `Send` and `Sync`, and a spawned task uses `Shared`. A link that is not loaded needs a read, so the adaptor follows it. `bigip-object` has no callback that loads. |
| bigip-conf-rs | No change. This repository does not use its packet tools. |
| f5q-rs | The command line uses the blocking facade. A query loads the kinds that it reads before it evaluates, so the evaluation is synchronous over a loaded view. Its network probes are its own, and do not use the adaptor. |

One rule for every language: the deadlines of a run are set only on `device.transaction(…, deadlines=…)`. Each wait takes the native limit of its language, or one `timeout` argument where the language has none. A limit of a wait never ends the run.

| Language | Async API | Sync API | Cancellation and deadline |
|---|---|---|---|
| Rust | `async fn`, at the root of `bigip_control` | `bigip_control::blocking`, with the same names | The `Call` limits a wait in both forms |
| Python | `AsyncAdaptor` with `async def`, for asyncio | `Adaptor`, with the same methods. It refuses to run in a running loop. | `asyncio` cancellation and `asyncio.timeout` for a wait; `timeout=` on a sync wait |
| JavaScript and TypeScript | `Adaptor`, with Promises always | `bigip-control/sync`, for Node, with the same names. It accepts only sync callbacks. The browser has only promises. | `AbortSignal` for a wait; `timeout` on a sync wait |
| Java | `AsyncAdaptor` with `CompletableFuture` | `Adaptor`, with blocking methods that wait with `get` in Java, so a virtual thread parks and an interrupt stops the wait | `cancel` and `orTimeout` of a future; an interrupt of a blocking wait |
| Kotlin | `suspend fun` and `Flow`, in `bigip-control-kotlin` over the async API of Java. It does not export `AsyncAdaptor`. | The blocking API of Java | The cancellation of the coroutine, and `withTimeout` |
| Go | None. Goroutines give concurrency. | Blocking calls | The `context.Context` of a wait |
| Ruby | None: Ruby is sync only. | Blocking calls. The binding releases the interpreter lock during each wait, so other Ruby threads run. A Ruby callback runs in a context that Ruby owns. | `timeout:` on a wait |
| Tcl | None | Blocking commands. A callback runs only on the interpreter that owns it, while its command waits. A registration that the command cannot serve is refused. | `-timeout` on a wait, and `interp cancel` |
| C and C++ | None: C and C++ are sync only. The completion of the ABI is internal to the other bindings. | Blocking functions, with submit, status and wait on a durable run | `timeout` in the options of a wait |
| Swift | A planned binding: the support matrix shows it as planned until an installed consumer compiles. When it ships: `async throws`, `AsyncSequence`, and a documented actor or executor for callbacks. It uses the same completion of the ABI. Values and loaded views stay synchronous. | None: Swift is async only | The cancellation of the task stops its wait |

### Estate transactions

The estate shows one transaction across many devices, with the same interface as a virtual transaction. `estate.transaction(release, stage)` is the program surface for a stage with more than one device. The plans, the orchestrator and the ports of [reconciliation](reconciliation.md) are for hosts. Each device is a participant with one virtual transaction. No device can commit together with another, so the estate gives a defined outcome, not one instant.

```rust
let mut tx = estate.transaction("release-42", &stage);
tx.edit_each(|authority, draft| apply_edits(authority, draft))?;
let prepared = tx.prepare(&call).await?;
let id = prepared.id().to_owned();
let outcomes = prepared.commit(&call).await?;
```

Both Rust facades use the same coordinator. The async form runs blocking
management I/O on the worker pool and keeps a stage with a caller-thread source
on the caller. The draft closure runs synchronously.

#### Two phases with a durable decision

1. **Prepare.** Admission records each run ID in the estate journal before preparation sends a change. Participants stage, apply copies, lock and validate the switch in parallel when their sources permit worker threads. The lease of each lock is longer than the expected commit. At most ten devices of a stage prepare at the same time. `Estate::parallel` changes this limit.
2. **Decision.** When every participant is prepared, the execution journal records the decision `commit`. This record is the commit point of the estate. Before it, any failure aborts every participant. This has no effect on traffic, except for a change [in place](#each-kind-in-the-switch). With the policy `revert`, the stage undoes that change after every participant stopped. The stage is not final until each undo has a known result, so `recover()` goes on with an undo in doubt.
3. **Switch.** After the decision, the coordinator switches each participant in the order of the release. Each switch has a fence, so the coordinator can try it again after `resolve`. A participant in doubt is resolved, never switched again without proof.
4. **Finish.** Readback, then save and sync on each device, then the release of old copies after the window.

**A participant that refuses after the decision.** Its lock was stolen, or the device changed. The estate is then partly switched. The release policy decides:

- `revert`, the default: the coordinator switches back each participant that committed, the last switch first. The first one that does not go back stops the rest, because a participant can need what an earlier one gives. A switch back is cheap, because the old objects are still on each device.
  - A participant that did not switch can have a change [in place](#each-kind-in-the-switch) from before its switch. The coordinator undoes it first, with the same inverse as for a run that committed: the last participant first, and the last unit first. This includes the participants after the one that refused.
- `hold`: the coordinator keeps the switched participants and reports the others for a decision.
- `retry`: the coordinator prepares the refused participant again and switches it.

**What the run records.** The epoch of the decision, the phase of each participant, the first failure and the disposition that was qualified. A `revert` is a compensation, not an undo: it checks again the ownership, the effect that was verified, the graph that serves now and the security posture. It keeps each dependency that a path that is not resolved, or that stays, can still use.

**A coordinator that restarts.** A new coordinator takes the run with a higher epoch, as the [execution contract](execution-contracts.md#leases-claims-and-fences) says. Without a decision record, it aborts the run. With one, it resolves and [audits](#audit-after-recovery) each switch, and continues. The policies `revert`, `hold` and `retry` act on the audits, not on the replies, and the estate outcome holds the audit of each participant. Before a coordinator records the decision, it checks that each lock is still held, with its token. A lock that is lost after the decision is the case of a [participant that refuses after the decision](#estate-transactions): the release policy decides.

#### The traffic commit point

Between the first switch and the last switch, traffic can see both versions. When the estate has one place that sends traffic to the devices, the estate makes that place the commit point:

- Each device prepares and switches the new version to a path that gets no traffic yet: blue and green are both ready.
- One switch on one device moves the traffic: a wide IP of the DNS module, an upstream virtual server, or a pool of devices. This is one native transaction, so the change is atomic for traffic.
- A revert is the same switch in the opposite direction.

The estate definition knows the traffic paths. The planner uses a traffic commit point when one exists. Otherwise the preview shows the interval with mixed versions and its order.

**A serving path through the DNS module.** The estate definition gives each path with `Estate::serving`: the DNS device, a wide IP of type A, and two cohorts. Each cohort is a pool of type A and the virtual servers of its listeners on each device.

- Exactly one pool is enabled. Its cohort gets the traffic, and the other cohort is idle. Any other count blocks the prepare.
- `tx.cohorts()` reads which cohort is live. The program changes the idle cohort. A change of a virtual server of the live cohort blocks the prepare, because it reaches traffic before the commit point.
- The prepare adds one participant for each path: a transaction on the DNS device that enables the idle pool and disables the live pool. It is the last participant, so it switches after every device. Its name is `traffic:<path>`.
- A refusal of a device after the decision stops before the traffic switch, so traffic stays on the live cohort for each policy. A revert of the traffic switch is the switch back.
- `tx.guarantee()` is `atomic-for-traffic` for the serving-path switch of independently programmed devices. A stage with a sync-group participant reports `mixed-versions` while the group converges, including when a DNS switch follows it.

#### Sync groups

A device group with configuration sync is one participant. Its switch goes to one member, and the commit of the participant is the end of the sync: each member reports the new commit of the group. A failover before the end of the sync serves the old version. The preview shows this, and the release can hold traffic changes until the sync ends. For each sync domain, the run tracks the commit on the writer, the convergence of the peers, the epoch that serves, the readiness at run time, and the save. After a failover during a sync, the run reads which member serves and its revision before it continues.

Attach the reviewed prior group revision with `tx.sync_group` and give the
authority map for every peer. Only the writer has a device draft. Use a
durable journal shared by those authorities and the hold policy. The stage
reserves the group before running the writer's prepare. The ConfigSync
request uses the writer revision captured under that reservation. The
journal holds the next switch until every peer independently reports that
revision. For a sync-failover group, supply the floating traffic group.
Every endpoint must report the same serving member and that member must
pass the configuration readiness gate. Take this evidence again before
the DNS switch. [F5 traffic group readback](https://clouddocs.f5.com/cli/tmsh-reference/latest/modules/cm/cm_traffic-group.html)

**DNS.** A change of a wide IP changes the answer of the writer. Recursive caches, connections that exist, other answerers and BGP convergence decide who sees the change, and when. A gate of the release qualifies that population, not only the commit.

#### Guarantees in the preview

| Level | Guarantee | When |
|---|---|---|
| Virtual, switch only | Atomic for traffic, at most one commit | Every change is in the switch or is a staged copy |
| Virtual with an in-place cycle | Each cycle is atomic, the rest is atomic | A WAF policy or an access profile with `in-place` |
| Per step | Each step is atomic | A role without data groups, or a module without a transaction |
| Estate with a traffic commit point | Atomic for traffic, one outcome for all devices | The estate has one traffic switch |
| Estate | One outcome for all devices, with an interval of mixed versions | No traffic switch |

Each level qualifies and shows its own guarantee:

| Level | What it guarantees |
|---|---|
| Transport | The delivery of each exchange, a limit on the request and the answer, a deadline, and the confidentiality of the carrier |
| Driver | The real unit of the protocol and its receipts: the ID and the queue of a REST transaction, a tmsh session, a WAF bulk task, a WAF apply, an access snapshot, a declaration task |
| One device | A qualified native switch can be atomic for the configuration, and can prove exclusion or attribution where the path supports it. Staging, save, convergence at run time, replication and cleanup each have their own result. |
| Estate | A durable decision of the coordinator, and an outcome of each participant that was verified alone |
| Wave and stage | Each wave records its participants, its admitted units and its barrier of convergence. A stage advances when its gates qualify the waves and the exposure now. |
| Release | The population that serves, the barriers of readiness, the exposure of traffic, drain and retirement, and a target of restoration that was verified |
| Run | The durable history of attempts, decisions, observations, recovery and compensation |

**One path for an atomic switch.** Every step, fence and token check of the switch must fit one native path and one principal. Before admission, the planner finds the drivers that can do every step of the switch. A change that only REST can make and a change that only tmsh can make give an empty set. Then the plan is blocked, or the program approves an ordered plan with the weaker guarantee. Qualification pins the guarantee that the program asked for, so no fallback at run time can make it weaker.

### Operations that are not objects

Each operation of a driver has one place in the adaptor, or stays an operation of the driver only.

| Driver operation | In the adaptor |
|---|---|
| Statistics, tmsh `show`, the state of members and nodes | Facets of objects. See [statistics through tmsh](#through-tmsh). |
| Identity, version, build and provisioned modules | `describe`, and the provenance of each view |
| iRule timing, profile timing and the connection table | Samples, through the profiler. A sample links to the rule, the virtual server and the members in a view. |
| Certificates, SSL profiles and cipher groups | Objects of their kinds. The TLS findings of the adaptor read the view. |
| UCS save, collection and download, backup, SCF fetch | Snapshot operations. Each returns a new archive source. See [artefacts](#artefacts). |
| qkview and packet captures | [Artefacts](#artefacts), with their retrieval |
| File upload and download | The native file calls of each driver. The `FileTransfer` interface of the adaptor uses them for file content, snapshots and policy documents. See [files and artefacts](#files-and-artefacts). |
| REST tasks and transactions | Native operations of the REST driver. The REST codec in the adaptor encodes the units with them, and execution runs the units. A program that calls them on the driver makes a raw write, as the [rule for drivers](#layers) says. |
| WAF tasks: apply, import, export, difference, merge, bulk requests, signature and threat campaign updates, learning | Apply is the step of the [apply cycle](#apply-cycles). The bulk task is the commit path of a WAF unit. Import and export move [policy documents](#policy-documents). The difference task gives evidence for the preview. Updates and learning are device operations, outside releases. |
| The generation action of an access profile, and its apply marker | The apply step and the pending marker of the [access cycle](#apply-cycles) |
| tmsh `asm policy`: create, activate, delete, save and load a whole policy | The lifecycle of a policy and its documents, when the profile has no carrier for the WAF service |
| tmsh verbs, such as install, load, save, reset-stats and reboot | Typed commands. The catalogue lists each command and its effect, so `qualify` can control it. |
| Logs | A read with a time range, outside the graph |
| Endpoint inspection and raw REST requests | The REST driver only. The REST part of the catalogue describes each route. |
| Declarative applications | Each declared application is an object, and links to the objects of the kinds that it declares |

### Content forms

A text field can have line breaks. The way to send it depends on the driver, and for tmsh it depends also on the path. A lab test on 21.1.0.4 gave these facts.

| Form | Examples | tmsh exec command | tmsh input | tmsh merge, as input | REST | Readback |
|---|---|---|---|---|---|---|
| Line | Most fields | Yes | Yes | Yes | JSON | Exact |
| Text with line breaks | Descriptions, the send and receive strings of monitors, banners, pages and headers of bot defense | Yes, in `"..."` | No | Yes | JSON string | Exact |
| Script body | iRules, iCall and CLI scripts, the sections of an iApp template | No. tmsh joins the lines, and a modify can give status 0 and change nothing. | No | Yes | JSON string | After the same normalisation. tmsh changes the indent of the first line. |
| File content | iFiles, external data groups, certificates and keys, the policies of modules, workspaces of iRules LX | No | No | No | No | The digest of the file |

- **The catalogue records the form.** The model part gives the content form of each text field. The tmsh and REST parts give the way to send each form, for each build. A field without evidence has the form `Unknown`, and `qualify` refuses a value with a line break for it.
- **tmsh sends a script body as a merge.** The driver sends `load sys config merge from-terminal` and the stanza as input. This needs no shell and no file, and a partition manager can use it. Input gives exit status 0, so the driver reads the error output, and the adaptor reads back.
- **The current merge changes.** `Writer::merge` writes a temporary file through bash, which only an administrator can do. It becomes the merge from input for every account.
- **Normalisation is data.** The catalogue gives the normalisation of each form, so the readback of a script body compares the same text that the device keeps.

### Files and artefacts

Each driver gives its own native file calls: REST uploads and downloads, SFTP, and base64 over a shell. `FileTransfer` is an interface of the adaptor over them. It selects one path for each operation from the capabilities of the session.

In Rust, `Device::files` returns the transfer qualified for that device's authenticated connection. `Device::make_artefact` runs the typed utility and returns a reference with its size and digest. `Device::fetch_artefact` checks the digest against that reference within a caller-supplied limit. `Device::artefact_archive` gives the same verified bytes to a read-only archive source.

```rust
pub trait FileTransfer {
    fn areas(&self) -> &[AreaCapability];      // the areas, and what this session can do in each
    fn upload(&self, area: Area, name: &FileName, bytes: &mut dyn ByteSource, digest: &Digest)
        -> Result<Staged, FileError>;
    fn download(&self, file: &DeviceFile, limit: u64) -> Result<Fetched, FileError>;  // bytes and digest
    fn remove(&self, file: &Staged) -> Result<(), FileError>;
}
```

An **area** is a named folder of the device, such as the upload folder, the archive folder, the SCF folder or the shared temporary folder. The catalogue gives the path of each area, the carriers that can write and read it, and the commands that accept a file there. A program never gives a free path.

| Carrier | Upload | Download | Who |
|---|---|---|---|
| A source URL | The device gets the content from a URL. tmsh and REST can do this for file objects. | | Each role that can make the object |
| A field | The content is the value of a field | The value of a field | Each role that can change the field |
| REST file transfer | The routes for uploads, archives, bulk files and WAF files, in parts | The archive and bulk routes | Administrator |
| SFTP and SCP | Any folder | Any folder but the archive and SCF folders, where BIG-IP 21.1.0.4 refuses each read. The SSH transport then reads the file through the shell of the same session. | Administrator with a bash login |
| A device shell | Base64 in parts, through `run util bash` or REST `util/bash`, then a digest on the device | Base64 or a digest | Administrator |

- **The default is a source URL.** The device gets file content from a URL outside the device, or from the agent. The agent serves the content of one operation at a URL with a token for one use, and checks the digest. The device must be able to reach that URL from its management address. Only when no URL is possible does the adaptor upload through the best carrier that the account has.
- **Readers have path rules.** `load sys config merge` reads only from the folders on the list of the device, and never from a URL. For a partition role, the source path of a file object must be in the shared or the temporary folder. The catalogue gives these rules for each command and build. The adaptor selects an area that the carrier and the reader both accept.
- **Each transfer has a digest.** After an upload, the adaptor compares the digest on the device with the digest of the source. An equal size proves only the size. Where the device gives no digest, the adaptor uses a qualified equivalent, such as an approved fingerprint of a certificate, or reports the content as not verified. A partial stage or an import in doubt leaves a protected obligation to clean up.
- **Staged files are removed.** The adaptor removes each staged file after the operation. If the account cannot remove it, the preview says so.

#### Artefacts

| Artefact | Make | Get back | Who |
|---|---|---|---|
| UCS | `save sys ucs`, through tmsh or REST | The archive route of REST, SFTP or the shell | Administrator |
| SCF | `save sys config file`, with `no-passphrase` | SFTP or the shell | Administrator |
| qkview | `run util qkview`, or the qkview task of REST | The download of the task, SFTP or the shell | Administrator |
| Packet capture | `run util tcpdump`, or the shell through REST. A count, a size and a time limit are necessary. | File transfer | Administrator |

- Each artefact operation returns a reference to the file, its size and its digest. A second operation gets it back, removes it, or opens it as a source, for example a UCS as an archive source.
- `save sys ucs` first saves the running configuration, with the unsaved changes of all partitions. Thus `qualify` treats it as a save. A change of provisioning can also save the configuration.
- `save sys config file` also writes a `.tar` file with the files that the configuration refers to, which can be large. The adaptor removes it through the device shell. When a file with that name is there before, the adaptor refuses to start (`bigip.artefact.exists`), because the device would write over it. The reference is only for the text.
- While the db variable `security.configexport` is `false`, the SDK exports no UCS or SCF without a passphrase. The adaptor reads the variable before the save, and refuses with `bigip.artefact.passphrase`. The error names the variable. `permit_unencrypted_export` turns this off too. If the device then refuses the save, the error has the text of the device. It names the variable only if that text is about an export or encryption. The adaptor never changes the variable. An SCF is not supported with a passphrase, so use the UCS on such a device.
- From a device in FIPS mode or Common Criteria mode, the SDK gives out no UCS or SCF without encryption, over SFTP, the shell or REST. The error is `bigip.artefact.unencrypted`, and it comes before the save and before the transfer. Use a UCS with a passphrase. The adaptor reads the db variables `security.fips140.compliance` and `security.commoncriteria`, which every role can read. A version without a variable does not have its mode. If the adaptor cannot read a variable, it refuses, because it does not know the mode. For a file that is already in the UCS folder, it first reads the start of the file, which shows if the file is encrypted. The rule is for the UCS and SCF folders. It does not look at a copy in another folder, or at a command that the program itself sends to the shell.
- `permit_unencrypted_export` turns this rule, and the check of `security.configexport` before the send, off for one call. It is off by default, and no environment variable sets it. For a new artefact it is the field `unencrypted_export` of `files::Permit`, for a download it is a method of the `Transfer`, and for `ssh_collection` it is an argument of `fetch_with`. The result has the field `unencrypted_export`, which is true only if the permission was necessary, and the reference of an artefact also has a warning in text. The SDK has no log of its own, so a program writes these to its log. The reference carries the permission for its own file, so that `fetch_artefact` gets it.
- The new file and its digest are the evidence of a save. Text of other programs, such as `tar`, is a warning in the reference. Text without a new file, or a message of the device, is a refusal, and the adaptor then removes each new file.
- A call with no deadline gives an artefact one hour, because a UCS can take longer than the 30 seconds of one exchange. While the device makes the artefact, one HTTPS exchange can take ten minutes, or the time that the call has left if that is shorter. A limit that the device sets for itself stays.
- A passphrase is a secret reference, as for other secrets.
- A passphrase of a UCS has 1 to 256 characters: ASCII letters, digits, spaces, and `! # % ( ) * + , - . = ? @ ^ _`. BIG-IP 21.1.0.4 takes these over tmsh and over REST, and it refuses each other printable character that the lab sent, and 257 characters. A space at the start or the end could get lost without an error, and a line break would start a second tmsh command, so the adaptor refuses them too. It always goes in double quotes, over tmsh and over REST, because the device reads an option of a REST save again as a command. The checks come before the send, with `bigip.artefact.passphrase`.
- An encrypted save over tmsh leaves the socket `.gnupg/S.gpg-agent` in the home folder of the account, and then each UCS save over REST can fail on this device. The adaptor removes the socket after its own save if it was not there before and the account has a device shell. It never removes an older one. When such a REST save fails, the adaptor looks for the sockets, and the error `bigip.artefact.agent-socket` names each path. Without a socket, the error says that the known cause is not there.
- `files::ssh_collection::fetch` gets an SCF, a UCS or both over SSH, and gives their configuration text. If only the text of a copied UCS cannot be read, the error has the copy. For a UCS, BIG-IP first saves its running configuration, so changes that nobody saved become permanent. It takes the passphrase of a UCS as a value. An SCF is not supported with a passphrase; use the UCS. An administrator can have a bash or a tmsh login, because each command goes to the device shell.

### Statistics

Statistics are a facet of the objects in a view, as configuration is. Four drivers give them, in different forms:

| Driver | Form | Names, as in the counter of packets in |
|---|---|---|
| iControl REST | `/stats` of a collection or an object. Each entry has a `value` or a `description`. | `counters.pktsIn` |
| tmsh | `show` with `raw` and `field-fmt`. See [through tmsh](#through-tmsh). | `counters.pkts-in` |
| tmctl | Rows of a table, in CSV. A row has key columns and value columns. | `counters.pkts_in` |
| tmstat | The same tables, read from the segment files. Each process and each TMM has its own segment. | `counters.pkts_in` |

Some statistics are only in tmctl and tmstat. Some are in all four. The units can be different: tmsh gives bits for an interface, and tmctl gives bytes.

**One catalogue entry for each statistic.** The entry has an ID beside the fields of the kind, such as `ltm/pool-member#serverside.bytes-in`, and:

- its sort: `Counter`, which only increases until a reset; `Gauge`, a current value; `Maximum`; `Number`, when no document or test shows whether it only increases; `Text`; or `Key`
- its unit, and the unit and scale of each driver form
- the name in each driver, and the table and column for tmctl and tmstat
- the merge rule for more than one segment, such as a sum for a counter

**Identity of a row.** A tmctl or tmstat row does not use the name of the object. For example, a pool member row has the pool, the address and the port, and the configuration names the member by its node. The tmstat part of the catalogue tells which key columns identify which kind and which fields. The adaptor joins the row to the object through the view, for example from the address to the node and then to the member. A row that agrees with no object, or with more than one, is reported with its keys, and is never joined by a guess.

**Samples.**

```rust
pub struct Sample {
    pub authority: Box<str>,
    pub object: ObjectRef,
    pub time: Option<SystemTime>,    // the time the device reported, when available
    pub epoch: Option<Epoch>,        // changes when the counters restart, such as a TMM restart
    pub source: SourceId,
    pub values: BTreeMap<StatId, Value>,
}
```

- A counter delta needs two samples of the same object and authority with a known, shared epoch. A lower value or a new epoch is a reset. A missing epoch leaves the delta unknown.
- The tmstat driver merges the segments of all TMMs with the merge rule of each column, as tmctl does. Each column has one rule: key, intermediate key, sum, minimum, maximum, bitwise or, first value, or newest value. Rows with the same key bytes merge into the first row in the order of the segments. The equivalence cases prove that tmctl and tmstat give the same sample. A private reader that follows these rules gave the same CSV as tmctl for each table of the lab segments.
- Some columns have a type of counter or gauge in the segment. The catalogue uses that type as evidence for the sort of the statistic.
- A live segment changes while the driver reads it. A change of structure raises a generation number, with a flag set during the change. The driver reads the generation before and after, and reads again if it changed or the flag was set. Counters change in place, so each value is as new as the moment of the read. A saved cluster file or snapshot is complete, because the device writes it under another name and then renames it.
- Each value keeps its source and its time, so a view can hold configuration from REST and statistics from tmctl together.

In Rust, `Device::statistics` adds the samples of one kind to a facet of the supplied view. It tries configured REST, tmsh and tmctl drivers in order and retains rows whose identity or values could not be resolved. A `TmctlDriver<Connection>` entry supplies statistics only and needs a REST or tmsh configuration driver alongside it. The role of the shell login must allow device-wide statistics. If that role lacks the grant, the adaptor can try the next configured route without running a shell command. An answered statistics error stops the lookup. `Facet::from_tmctl` and `Facet::from_tmstat` join a supplied tmctl source or saved segments to the same view. Live samples leave time and epoch absent when those facts are unavailable.

On BIG-IP 21.1.0.4 lab2, two reads three seconds apart showed the aggregate `tmctl -d blade` label advancing with the device clock while the direct `tmm0` segment label and TMM process ID stayed stable. The read-only virtual-server and pool-member schemas showed event and action fields but supplied no counter-generation field in the inspected columns. Preserve absent sample time and epoch until a route establishes when the values were sampled and can distinguish object counter reset from a TMM restart.

**IDs for each facet.** A statistic and a field of the running configuration with the same name have different IDs, one for each facet.

**What makes two forms one statistic.** The drivers use different names and, for some fields, different units. One catalogue entry has more than one native form only when the units and the merge rule agree, after the scale of each form. Each value keeps its precision, its time and the members that it covers. A counter that is missing, was reset, or cannot be compared with the one before is incomplete evidence: a gate of an application that needs it does not pass. A tmstat reader of saved files and a privileged shell that reads live segments are two different capabilities, each qualified alone.

#### Through tmsh

The tmsh driver reads state and statistics with `show`, and always adds two options:

- **`raw`.** Without it, tmsh rounds large numbers, as in `77.0K` for 77040. A rounded number is not a value, so the adaptor refuses a statistic from tmsh output without `raw`.
- **`field-fmt`.** It gives the result in the syntax of a configuration: one block for each object, with a header of kind and name, and a line for each field. The names of the fields are paths with dots, such as `counters.bits-in`. REST `/stats` uses the same paths, with each part in camel case, such as `counters.bitsIn`. Thus one entry in the catalogue describes a statistic for both drivers.

Some facts about this output:

- Some components read an option as the name of an object. The driver then sends the command again without that option, as the code does now. The tmsh part of the catalogue records the options that each component accepts, so the driver sends the correct command the first time.
- A header in `field-fmt` does not put quotes around a name that has spaces. The reader uses the form of the header from the catalogue, and the `name` field in the block when the block has one.
- Some fields of a statistic are text, such as a status or a media type. They use the values of the catalogue, as other fields do.
- The table output of `show` without `field-fmt` is for people. The driver gives it only as text, and the adaptor does not read it.

### One object across drivers

No driver can do everything. Some kinds can be made or changed only with tmsh. Some statistics are only in tmctl and tmstat. Some fields are only in REST. The adaptor joins all of them into one object, and the program does not choose the driver for each fact.

- **One identity.** Each driver gives `Input` records that the adaptor joins to one `ObjectRef`: by full path for configuration, by key columns for statistics, and by digest for [certificates and keys](#certificates-and-keys). The rules are in the catalogue.
- **Facts route to drivers.** The capability part of the catalogue tells, for each field, statistic and operation, which drivers can give or do it on which builds and with which account. For a read, the adaptor makes one plan, sends one batch to each driver that it needs, and joins the results. The [profile](#capabilities) gives the order when more than one driver can give a fact. If the read of a later driver fails, the answer of the first driver stays. Only the fields that it did not give are unread, with the reason.
- **Values keep their origin.** Each value records its source, its time and its revision. If two drivers give different values for one field, the view keeps both and reports the difference. It does not choose one in silence. The field keeps the value of the first driver in the order of the profile. `observation.differences` gives the value of each other driver, and `view.differences()` lists each such field. `observation.sources` gives the driver of each field that another driver gave, because the first driver does not give it.
- **Revisions.** Drivers can read at different times. The adaptor records the revision of each batch. If the revision changed between batches, the adaptor reads again, or marks the view as made from more than one revision.
- **Writes.** The planner gives semantic operations. For each operation, the adaptor selects a codec from the capability records, for example tmsh for a kind that only tmsh can make. A draft that needs more than one driver is one [virtual transaction](#virtual-transactions): the adaptor stages what it can before one switch, and the switch holds the rest. The preview shows the guarantee. The adaptor reads back after the switch.
- **One switch first.** The switch is one native transaction, so it goes through one driver. The first driver in the order of the profile that carries the whole change, with a capability record for each operation, carries it. Only when no driver carries the whole change in one transaction does the plan run as ordered groups. A merge of an iRule over tmsh is always a group of its own, because tmsh takes no merge in a transaction. Then each group commits in its own native transaction with its readback, after a lock on each key, and the last group is the switch. This guarantee is weaker, because a failure can stop the run between groups. The preview lists the groups, each with its driver and its keys. The program accepts the weaker guarantee with `tx.accept_ordered()`. Without it, the plan fails with `bigip.plan.ordered`.

### Errors, calls and sessions

- [Retries and errors](errors.md) give the full rules: which layer tries again, the retry class of each operation, one taxonomy of errors, and its native form in Rust and each binding.
- Each layer has its own error type, and each type converts to the `Problem` of the [public API](api/README.md#common-records). A `Problem` has a stable code, a class, the certainty of delivery and the source path.
- The transport sets the delivery: `NotSent`, `MaybeDelivered` or `Answered`. No layer above it changes the delivery.
- The driver adds the native class, such as `NotFound` or `Denied`, the HTTP status and the message ID of the device, and tries an exchange again by its retry class.
- The adaptor adds the key, the field path and the operation.
- No layer reads the text of an error to make a decision. The driver uses the message ID.
- A `Call` goes down through every layer with its deadline, its cancellation and its limits. A transport applies the remaining budget to each exchange. The `Call` of a wait ends at the wait. A run has its own `Call`, with the deadlines of its phases, so a cancelled wait never reaches the drivers of the run.
- A transport owns its connections and their pool. The REST driver owns the login, the refresh and the revocation. The shell over REST transport and the engine codecs use that REST session, so an appliance has one login for each account.
- An `Appliance` closes the sessions that it opened. A session from the caller stays open.
- **Shared sessions.** A caller can export a session of the REST driver as a handle: an opaque reference to a broker, with its expiry, its revocation and the scope of its principal, as [secrets](secrets.md#the-path-of-a-value) say. The token and the password stay in the broker. Another process imports the handle and uses the same login through the broker. Only the process that opened the session revokes it. BIG-IP limits the number of tokens for each user, so a host that starts a process for each task, such as Ansible, must share one session.

### Connections and drivers

Three things open a device, one for each layer, with the same names in each binding.

| Thing | Layer | What it gives |
|---|---|---|
| `Connection` | Transport | The carrier to one authority: `Connection.https(authority, account=…, tls=…)`, `Connection.ssh(authority, account=…, known_hosts=…)`, `Connection.shell_over_rest(https)`, `Connection.file(path)` or bytes, a fixture device, or an exchange function of the user. It holds no password. |
| A driver | Driver | The raw interface over a connection: `RestDriver(https)`, `TmshDriver(ssh)`, `TmctlDriver(ssh)`, `TmstatDriver(ssh)`, `TmuiDriver(https)`, `ArchiveDriver(file)`. It is the raw layer of the binding, so a program can also use it alone. |
| The adaptor | Adaptor | `Adaptor.open({authority: driver or [drivers]}, providers=…)`. A list is the order of the drivers for that authority. |

- **Credentials.** `Providers(credentials=…)` is a function of the user. The driver asks it for the secret of an account at each login, so a rotation needs no new connection, and no connection or driver holds a password. The REST driver of the library uses the token login; the SSH transport uses the password. A login over SSH costs about 0.6 s, and one tmsh list costs about 0.2 s (LAB-98). So the tmsh reads, and the shell commands that read a file, share a login: for 10 s with no request, and for 60 s at most. A change ends it, and the readback of the change is on a new login. A request goes again only when a kept connection opened no channel for it, because nothing was sent.
- A carrier that a driver needs beside its own, such as the shell for files or the carrier of the `/mgmt/tm/asm` routes, is an option of the driver.
- The word `profile` is not used for this, because it names BIG-IP objects.

### Capabilities

- The codec of each source registers what it can do: the operation, the kind or family, the facet, the schema range, the build range and the evidence.
- `describe` gives the coverage of a kind for each operation: observable, understood and manageable, as the [shared catalogue](shared-catalogue.md#coverage-by-operation) specifies.
- If an appliance has more than one source, the list of its drivers gives the order: `Adaptor.open({"east-a": [RestDriver(https), TmshDriver(ssh)]})`, with the same names in each binding. Each driver keeps the account of its connection. The adaptor uses the next source only after a failure with `NotSent`, or for a kind that the first source cannot reach, such as `zonerunner/view` over REST. A reply that the device has no such kind never makes an object absent: without another source, the object is unknown, and a load of the whole kind fails. Each observation keeps its own source. Two sources that give different identities stop the read with `bigip.device.identity-changed`.
- SSH and shell over REST are two transports of the tmsh and tmctl drivers. They must pass the same tests.

### What goes away

`lifecycle::Kind`, `ObjectKind`, `LtmReader` and its readback types, the archive projections, `object_to_scf_stanza` and the Python `Graph` all go away. Typed classes for each kind are generated from the catalogue, in Rust and in each binding, as the [shared catalogue](shared-catalogue.md#what-is-generated) specifies. `bigip_object::ObjectId` holds an `ObjectRef` and an authority. The control facade exports it as `bigip_control::ObjectId`. It is the [native key](naming.md#identity) in Rust, and the public record [`Key`](api/README.md#common-records) on the wire.

**Public names that go away.** Each has the one replacement in the table, in every binding that has it. The old name is deleted in the change that gives the replacement, with no alias ([names](#names)).

| Now | The one way |
|---|---|
| Rust `Appliance::connect`, `ReadSession::open`, `ReadDriver::observe`, `ArchiveDriver::open` | `Adaptor.open`, `adaptor.device`, `device.load` |
| Python `Adaptor(driver=…, authority=…)` and its handles for each object, such as `Adaptor.pool()` and `virtual_server().read_configuration()` | `Adaptor.open(drivers)`, `adaptor.device`, `device.load` |
| `Adaptor.tmsh` and other raw calls on the adaptor | The driver, as a raw layer, as the [rule for drivers](#layers) says |
| JavaScript `createClient().adaptor({…})`, Go `Client{}.Adaptor(…)`, Ruby `client.adaptor(driver:, authority:)` | `Adaptor.open(drivers)` |
| Java `ReadSession` with `openSsh`, `openRest` and `openTmshOverRest`, and its checked exceptions | `Adaptor.open(drivers)`, and the unchecked taxonomy |
| Properties that read the device for each access, in Python, Ruby, Go and JavaScript | A property of a loaded view, and `device.load` |
| `draft.plan`, Go `Draft.Plan(ctx)`, `Plan::preview` and `Plan::preview_readers` | `tx.preview()`, or `draft.preview()` offline |
| `CheckedChange`, `ensure`, `Writer`, `apply_declared` | The transaction |
| `write_secret`, `retire_secret` | A secret field of a transaction |
| `FixtureRollout` and its `apply` and `rollback` | `estate.transaction` with the fixture backend, and `outcome.revert()` |
| The browser `invoke` and `free()` | The promise API, and `Symbol.dispose` |

## Accounts, roles and partitions

An account on a device has a login shell, and one role in each partition that it can use. These limit the drivers, the kinds, the operations and the statistics that a session can use. A lab test with each built-in role in one partition gave the facts below. The adaptor, the estate and the applications use them, so a plan fails before a change, not during it.

### Login shells

| Login shell | SSH exec | SSH input | SFTP | Device shell | Who can have it |
|---|---|---|---|---|---|
| bash | Runs a shell command. `tmsh -q -c` runs tmsh. | Shell commands | Yes | Yes | Administrators only |
| tmsh | Runs the string as tmsh commands. `;` separates commands. The exit status is 1 after an error. | tmsh commands, line by line. The exit status is always 0. | No | `run util bash -c`, for administrators only | Every role |
| none | Refused | Refused | No | No | Every role. REST still works. |

The tmsh driver and the transports use these rules:

- The SSH transport finds the login shell once for each session, and records it in the session.
- The SSH transport sends a keepalive after 5 seconds without data. A server that sends nothing for 15 seconds has lost the connection, so the exchange ends as a lost reply before its limit. A long command does not end this way, because the SSH server answers while the command runs.
- With a tmsh login shell, the transport sends the request as the exec command. It does not put `tmsh -q -c` before it, and it does not send it as input. Thus each request has an exit status.
- `create cli transaction` is refused in an exec command. A transaction goes as input, which always has exit status 0. It is atomic only when tmsh takes each line, so the driver sends the lines one time without the `submit` before. The driver finds the result in the text, and the adaptor reads back each change. An exchange that ends without an exit status, such as a cut connection, is a lost reply, so the fence or the content settles it. If the text shows no failure and the readback does not show the change, the fence or the content decides too.
- There is no SFTP or SCP with a tmsh login shell. File reads for the archive and tmstat drivers then use a REST download or the shell of an administrator. See [files and artefacts](#files-and-artefacts).
- tmsh shows the names of a partition user relative to its partition. The driver always starts from `/` and writes full paths.
- An administrator with a tmsh login shell has a `ShellCarrier` through `run util bash -c`. Thus the tmctl driver works for it. No other role has a device shell, through SSH or REST.
- **Classes of capability.** A simple command in an exec, a transaction script as input, a shell wrapper, and input that holds a secret are four classes. Each has its own evidence of dispatch and outcome, so the catalogue qualifies each alone. The tests cover each failure alone: a folder change that fails, a warning on stderr, and an exit status that is lost.

### Roles

| Role, in its partition | Changes | Cannot |
|---|---|---|
| Manager | Nodes, pools, members, monitors, profiles, data groups, iRules and virtual servers. A virtual address gets the default route domain of the partition. | SNAT pools, route domains, keys and certificates |
| Application editor | Pool members: add, remove, enable and disable. Data group records. | Virtual servers. New pools, data groups and iRules. |
| Operator | Enable and disable members | Everything else |
| iRule manager | iRules and data groups. It can read the LTM log. | Pools and virtual servers |
| Certificate manager | Keys and certificates | Other kinds |
| Administrator | Everything, in all partitions | |

- Every role can read `/Common`, list the partitions and the users, and read statistics through REST and tmsh.
- A role cannot see the objects of another partition. A read gives "not found", as for an object that does not exist.
- Only an administrator can use a device shell, read the connection table, save or download a UCS archive, save an SCF to a file, make a qkview or a packet capture, run tmctl, or upload and download files. A partition role has no way to put a file on the device. It can only give a URL from which the device gets the content.
- tmsh and REST remove the commands that a role cannot use. The error is a syntax error, `"virtual" unexpected argument`. Other refusals say "Authorization Error" or "Access Denied".

**Errors.** A syntax error for a command or field that the catalogue has on this build, on a module that is provisioned, is a refusal by role. The driver gives the native error as it is. The adaptor classifies it as `Denied { reason: NotInRole }`, not `Invalid`, and the class is permanent for that session. A module that is not provisioned gives the same error, so the adaptor reads the provisioning first, and then the class is `Unsupported`. A REST refusal from such a module can look like a generic HTTP error, and the same check applies. Text is not the decision: the adaptor compares the command with the catalogue and the access of the session.

### Access in the adaptor

```rust
pub struct Access {
    pub account: AccountRef,                    // a name and an authority; never a secret
    pub shell: LoginShell,                      // Bash, Tmsh or None
    pub roles: BTreeMap<Partition, Role>,       // as the device gives it for this account
    pub grants: Grants,                         // from the roles part of the catalogue
    pub evidence: Vec<Evidence>,                // probes and refusals in this session
}
```

- The adaptor reads the partitions and roles of the account from the device when a session opens. Every role can read its own user.
- A new **roles** part of the catalogue gives, for each built-in role and build, the kinds and operations, and where tested the fields, that the role can read and change. It also gives the facets, the utilities and the device operations. A lab run adds evidence, and a review accepts it, as for other capabilities.
- `Grants` is the result for one session. `describe` gives the coverage of each kind for this session: observable, understood and manageable.
- `ReadCoverage.visible` is the partitions of the account and `/Common`. A read of a partition that the account cannot see never gives "absent".
- `qualify` refuses an operation that the grants do not include. The reason names the role and the partition.
- The capability of a driver depends on the account. For example, tmctl and the connection table are not available to a partition role. Statistics then come from REST or tmsh only.

**Principals.** An appliance can have sessions for more than one account, such as a provider administrator and a tenant manager. Each session belongs to one principal. A plan names its principal, and the adaptor uses only the sessions of that principal. The adaptor never uses a stronger account to complete a plan of a weaker one.

**Saving.** A plan for a partition saves only that partition, with `save sys config partitions { ... }` in tmsh. A full save needs a grant for all partitions. In Rust, `Device::save_partitions` saves the partitions that the program names, over REST or tmsh, and never by itself. `Common` is not permitted yet. The save takes the lock of the device, so no run changes the device at the same time.

### Estates and tenants

An MSP has one estate with many tenants. Each tenant has a partition, a route domain, its accounts and its applications. The [estate definition](estate-definition.md#small-and-large-estates) already gives `space -route-domain` and `role -folder -space` for each customer. These items add:

- **The accounts of a tenant** on each device, as credential references with a principal. The credentials resolve in the worker, as other credentials do.
- **What the provider prepares** before a tenant can deploy: the partition with its default route domain, VLANs and self IPs, SNAT pools, keys and certificates, and the shared profiles in `/Common`. A tenant role cannot make these. The provider plan runs with the provider principal, one time and when the landing area changes.
- **What the tenant owns**: the objects in its partition that its plans make. The [ownership rules](naming.md#ownership) do not change. The partition is the owner boundary.

The estate check fails if an application of a tenant needs an object that only the provider can make and that the landing area does not have.

### Applications and blue/green in one partition

A plan has two sets of needs: the operations to prepare a mechanism, and the operations to run each release. The adaptor compares both with the grants of the principal. Each [mechanism](application-schema.md#controls) in a pack states its needs, so the planner can select one that the role permits.

| Role of the tenant | Mechanism | Prepare | Each release |
|---|---|---|---|
| Manager | Selection: switch the pool of the virtual server | Tenant: the green pool, its members and monitor, and a fence data group | One transaction changes the pool and the fence. Rollback changes them back. |
| Manager | Weighted: an iRule and a data group | Tenant: the rule, the data group and the attachment | Change the data group record |
| Application editor | Weighted: an iRule and a data group | Provider or a tenant manager: the rule, the data group, the attachment and both pools | Change the data group record. Add or remove the members of a pool. |
| Operator | Availability: two member sets in one pool | Provider or a tenant manager: one pool with the blue and green members | Enable the green members and disable the blue members. This is not atomic: the preview says so. |

- A lab test ran each of these in one partition: the transaction through tmsh input, and through REST for an account without a shell. The member state and statistics of green were readable by each role.
- The fence of the [execution contract](execution-contracts.md) is a data group in the partition of the tenant. A manager or an iRule manager can make it. For other roles, the provider makes it in the prepare plan.
- The route domain comes from the partition. The planner writes addresses without it only where a manager cannot set the route domain, and then the baseline holds the default of the partition and the driver checks it again before the commit, as [the object model](object-model.md#names-folders-and-partitions) says. The readback has the route domain only when it is not the current default of the partition, so the loader adds it. The equivalence cases include this.
- If no mechanism fits the role, `plan` fails with the operations that are missing, and the role that has them.

## Engines

An engine is a service of the device that takes a document and makes native objects from it: the Declarative API, AS3, FAST, iApps, DO and the declaration of TS. An engine is not an interface, so it is not a driver. Each engine has a codec in the adaptor, over the iControl REST driver, which gives paging, batches and tasks.

**Engine applications.** An engine document is an application beside the native applications. The code of an engine is split by layer, as all other code is: its codec is in `adaptor/src/codec/`, its planner rules are a module of `bigip-planner`, and its application part is a module of `bigip-application`. No package is for one engine. The application part renders the document, and gives these facts to the planner:

| Fact | What it is |
|---|---|
| Footprint | The objects that the engine owns. AS3 owns the whole partition of a tenant, and deletes the objects that it did not make there. The Declarative API owns the folder of an application. iApps own the folder of a service, and the device refuses other writes to it. DO owns each class that it declares, on the whole device. |
| Claim | The footprint is claimed for `engine:<name>:<document>`. A native step into it is the blocker `bigip.ownership.other`. |
| Preview | The native difference, as a change set of the model. The AS3 dry run with its trace gives it; FAST renders to AS3 first. The Declarative API document lists its native objects. For DO the difference is of its own classes, and for iApps only the footprint is known, so these previews are marked incomplete. |
| Inverse | The previous document or parameters. |
| Marker | How `adopt` finds a document that is already on the device: the AS3 tenant and stored declaration, `appService` on each object, or the stored DO declaration. |
| Effects | An effect of the deploy that the preview shows, such as a save of the configuration. A transaction accepts it, as it accepts an irreversible step. |

**Order and links.** An engine document can link to objects in `/Common` and to objects of another owner, such as a VLAN that DO declares. The planner orders the steps by these links, and blocks a change that removes an object that another document uses.

**Typed documents.** `bigip_application::as3` and `bigip_application::fast`, with the feature `document-types`, have a Rust type for each class, block and set of words of an AS3 or a FAST document. A tool makes them from the [document types](../../catalogue/README.md#the-documents-of-the-engines). The word that selects the properties of a block, such as `monitorType`, is an enum with these properties. A reference is `use` or `bigip`, and `Declaration::follow` gives the object that it names. The debug text of a type never shows a secret. A program that reads an object and writes it again loses a property that the types do not know, so look at `warnings` first. The resources of a Declarative API document are native objects, so `codec::declared::document_view` gives them as a view with the types and links of their kinds, without a device.

**Device engines.** DO and the TS declaration change the device, not an application. They are engines of the [baseline](#baseline), with device scope. `bigip_application::onboarding` has a Rust type for each class, block and set of words of a DO document, made from the [document types](../../catalogue/README.md#the-documents-of-the-engines). A `Declaration` reads and builds the document, and follows its links. Before a preview or a deployment, the SDK refuses a known property with a wrong type. It only warns about a name that it does not know. The data path of TS (the streams and their consumers) is a package of its own, not part of this library.

**Extensions.** The iApps LX package manager installs and removes extension packages. This is a typed operation of the device in the adaptor. `describe` gives each installed extension and its version, There is no pin. The codec reads the installed version and the schema that the engine gives, and uses them. `qualify` refuses a deploy to a device that does not have the engine, or a document that the installed schema refuses.

## Baseline

The baseline is the second branch beside the workload branch. It makes a device ready and keeps its base configuration: the first contact, the licence, the modules, the software, the network of the device, its HA, and the device engines. The workload branch (native applications and the engine applications) needs a device that its baseline made ready.

| Level | What it gives |
|---|---|
| Driver | The raw interfaces, as for any step |
| Adaptor | Typed operations of the device, over tmsh or REST: first contact, licence, provision, install, boot, trust, device group, sync, failover. Each one names its effects. |
| Estate | The baseline of each device, from the estate definition. `orchestrator::rollout` plans and applies it, and the audit compares it. |

- **Native first.** The first baseline engine is our own: typed steps with their effects. DO, Ansible and Terraform are other ways to deploy a baseline, and come after it.
- **First contact is in the library.** The first password change (with SecretTokens), the licence (activation with a key, a dossier for a function of the user, or a licence text), and readiness. The management address of a new device comes from outside: the hypervisor, the cloud, DHCP or the console.
- **Effects.** A device step can save the configuration, load the saved configuration again, restart services or need a reboot. A licence, a change of modules, trust and a received sync save on their own. The preview gives each effect, and a transaction accepts each one, as it accepts an irreversible step. The planner orders the steps of a device so that a save or a load loses no change.
- **A reset of counters** is a step of one device for one virtual server, pool or iRule, through tmsh. It has no inverse, and the program must accept it. A reset of a pool also resets its members. A manager can reset the objects of its partition. Through tmsh such an account gets an empty list of devices, with no error, so the step reads the local device over the REST driver of the same device. With tmsh alone, the reset is refused. The review holds no values, because traffic changes them. The receipt keeps the counters from just before the command. The acknowledgement proves the reset. After a lost reply, only a counter that is lower than before proves it, and the command never goes again. iControl REST can give the old values in a read right after a reset, so no REST read is used as proof.
- **Readiness** is a set of checks: MCP running, `sys ready`, REST available, and the services that the next step needs. A login is not readiness.
- The running licence report supplies the covered version, platform, end date and service-check date. Read it through a protected carrier and expose only these fields. The local licence readiness flag reports whether the device can process licensing commands. Expiry and module eligibility require additional evidence.
- The native DNS and NTP drafts change the running management singletons with device-wide exclusion. DNS lists and time sources keep their order and an omitted list remains unmanaged. Readback establishes the configured lists. Resolver reachability, time synchronization and persistence require separate evidence.
- **The audit of a device group** reads the numeric commit ID, originator, device data ID and native timestamp from every expected member. Each protected management endpoint must identify itself as the reviewed peer and report the full expected membership. An audit reports convergence only when every member revision matches the expected commit at every endpoint. Identical duplicate rows are accepted. Conflicting, missing or uninitialised evidence cannot establish convergence. This observation is made at read time. Persistence, the serving revision and exclusion of other writers require their own checks.
- **Destroy** relinquishes the device by default: the library releases its claims and stops management. It does not reset or delete the device.

### Decisions of the user

A business rule is a function of the user, in Rust or the language of the binding, with a default in the library. The planner and `orchestrator::rollout` ask it at a fixed point, with the facts of that point, and record its answer in the plan digest. The user can replace each default.

| Decision | Asked | The function gets | It returns | Default |
|---|---|---|---|---|
| Save | After a commit, after the audit of a run, and at the end of a rollout | The device, the outcome, the result of the audit, and the unsaved changes of other owners | Save now, save at a later point, or do not save | In a rollout, save after the audit passes (the finish step). In a device transaction, do not save. |
| Accept an effect | In `qualify`, for each step with an effect: a save by the device, a load of the saved configuration, a restart, a reboot, the loss of contact | The step, the effect and the device | Accept, or refuse with a reason | Refuse a load of the saved configuration while there are unsaved changes; accept the others that the transaction accepted |
| Destroy | When a device goes out of the estate | The device and its claims | Relinquish, or reset to the default configuration | Relinquish |
| Licence | At first contact and when a licence ends | The device, its dossier | A key to activate, a licence text, or a refusal | Activate with the key of the device |

Examples in the manuals show other rules: save after the audit and only in a change window; save on each member of a device group after its sync; never save on a device that another tool owns.

## Advanced WAF

The adaptor understands every configuration item of Advanced WAF that the Configuration utility can make, and the catalogue describes each one. A program reads, compares, plans and changes each item as a field of an object, as for LTM. A lab study on 21.1.0.4 gave the facts in this section. The evidence is private.

### How the device keeps it

- One WAF service owns all WAF configuration. It keeps it in its own database, not in the configuration files of the device. tmsh and the saved configuration show only the shell of a policy: its name, state, encoding and template.
- The service has one protocol, with the form of iControl REST. The `/mgmt/tm/asm` routes of the web server, the WAF pages of the Configuration utility and the tmsh `asm` commands all use it. A lab test gave the same replies through HTTPS and through the local interface of the service from the device shell.
- The service makes its routes and checks its values from an entity schema that the software image contains. The schema gives each entity, its routes, its fields and their rules.
- The WAF pages of the Configuration utility are a client of the same routes. A few pages read the database of the service directly, for request details and some lists. Each of these facts also has a route.

Thus there is no driver for the Configuration utility. It would get the same facts through HTML that changes with each release.

### The WAF part of the catalogue

The captured layer of the WAF part is generated from the entity schema of each build. Each entity becomes a kind or a part, and each field becomes a field of the model.

| In the entity schema | In the catalogue |
|---|---|
| The policy | The kind `asm/policy` |
| An entity with a route at the top level, such as signature sets, server technologies or policy templates | A kind, such as `asm/signature-set` |
| An entity with a route under a policy, such as URLs, parameters, headers, cookies or file types | A part of `asm/policy`, such as `asm/policy/url`. An entity under a part, such as the parameters of a URL, is a part of that part. |
| The fields that make a record unique, such as the name and protocol of a URL | The key of the part. The `ObjectRef` of a part is the full path of the policy and this key. |
| The identifier that the service makes for each entity | A native handle only. A link or a key never uses it, because the lab did not prove that it is stable across devices and imports. |
| A field that refers to another entity, such as a signature set of a policy or the parent of a policy | A link, with its target kind. The settings on the reference, such as alarm and block on a signature set, become link settings. |
| A nested record or list in its own table | A `Record`, `List` or `Map` value. A positional list keeps its order. |
| A map from stored values to REST words | An enumeration. `OpenEnum` keeps a word that a later build adds. |
| Fields that have a meaning only when another field has a given value | A `Choice`, or a condition on the field. A draft cannot set a field whose condition is false. |
| Minimum, maximum, length, characters and required values | Validation of the field, which the model checks before a plan |
| A rule that the service checks in code, such as two options that cannot be on together | A named rule. A pack reviews it and gives it as data. A rule without a review is "checked by the device": `qualify` says so, and a rehearsal can check it. |
| Defaults, factory objects and the values of a template | `Origin::Default`, with the template as the version. A factory object, such as a default header, is an implicit object that a plan cannot delete. |
| Inheritance from a parent policy, by section | `Origin::Inherited(parent)`. The pack gives the sections, the fields of each section, and whether a child can override it. |
| A feature switch or a module that a field needs | A requirement of the field. On a device without it, the field is `Unread` with that reason. |
| A field that the service calculates, or that is read-only | A read-only field. A draft refuses an edit. |
| The build where a field became deprecated, and the field that replaces it | The status of the field for each build, and an alias to the new field |
| The name of a field in the policy document and in the XML export | The document form of the field. See [policy documents](#policy-documents). |
| A field that the service copies into the device configuration | The tmsh part of the same field ID |
| A composite field: a check flag and a value, which the Configuration utility shows as one control, such as "Any" or a length | One item of the model with two stored parts. A draft sets both, so a value never goes without its flag. |
| Display names | Labels for `describe`, the bindings and the manuals. The audit codec also uses them, because an audit entry names a field by its display name. The entity of the entry chooses between fields with the same name. |
| A control of the Configuration utility that writes several fields from one choice, such as the learning speed | A preset: a named set of values over real fields. The fields are the state. `describe` shows the preset when the values match it. |

- Signatures and threat campaigns come from updates of the device. They are observe-only objects, which the update owns. A policy links to them with settings, such as enabled and staged. A user-defined signature is a normal object.
- Fields that the service keeps only for itself, and that no route gives, are not in the model. The catalogue lists them, so that the coverage check accounts for each one.
- The schema is a captured fact. The links, the keys of positional lists, the rules in code and the effects on traffic are reviewed facts, as for other packs.

### Coverage of the GUI

"Every item that the GUI can make" is a test. The catalogue has a coverage entry for each page and each control of the Security menu of the Configuration utility, and CI fails on an entry without a field ID. Items outside the WAF service, such as logging, bot defense and DoS profiles, resolve to the REST and tmsh parts.

1. **Static.** Scan the code of the pages for each route and each field that a page reads or writes. Each must resolve to a field ID.
2. **Live.** On a lab device, open each page in a browser and save each form with a change. Record each request that the page sends. Each must resolve to a field ID.
3. **Audit.** After each change, read the audit log of the policy from the WAF service and the audit log of the device. Each entry must name a field ID. This finds a change that a page makes indirectly.
4. **Round trip.** For each template, make a policy, change each field through the adaptor, and read it back through each carrier and in the policy document. The values must agree.

The schema also gives the fields that no page shows, so the catalogue has them too. The test proves the other direction: the GUI makes nothing that the catalogue does not know.

- A first pass on 21.1.0.4 read each policy page of the newer pages and saved sample forms, including one older page. Each route that the pages read was a route of the schema. Each audit entry of the sample saves resolved to a field, after composite fields were added.
- A page sends fields that did not change with the fields that did. A difference compares values, not the fields that a request carried.
- The older pages post forms to the device, which then calls the WAF service. The browser sees no request of the service, so for these pages the audit step is the evidence.
- A second pass read the code of each older page and saved a sample of them, with a read of the device before and after each save. Each write of an older page names an entity of the schema, except one. That one sets a field of a device group in the device configuration, which turns WAF replication on.
- Some entities that the older pages write have no REST route, and are not in the device configuration either. These are device-wide settings of the WAF service, the protocol security profiles for FTP and SMTP, and the link from an LTM profile to its security profile. The WAF driver reaches them only over the shell, through the local interface of the service. The catalogue gives each such entity the drivers that can carry it, and `qualify` refuses a change to one when none of these drivers is available.
- An older page sends its requests one at a time. When the service refused a request, the requests before it stayed in effect. The adaptor never uses this path. A partial change that a person makes through it is drift in the next readback.
- A create can make other objects. A login page on a new URL also made the URL, its default content profiles and a file type. The WAF part declares these as effects of the operation, so the readback expects them and does not report them as drift.
- The audit log names a list field in a different form from a single field. The audit codec reads both forms.

### Policy documents

The vendor document of a policy is a second form of the same fields. The export task and tmsh `save asm policy` give it as full JSON, as minimal JSON or as XML. The minimal form holds only the differences from the template of the policy.

- The catalogue maps each field of the document to its field ID. The document codec reads a document into the same objects and parts as the entity reads. The equivalence cases prove that both give the same view.
- An import with overwrite replaces the whole policy and keeps its identity. A lab test showed that parts that are not in the document go away. Thus a document write is a replacement of every part, and the preview shows it as such.
- A document is the inverse of a large change: export the minimal document before the change, and import it with overwrite to restore. The history of the policy keeps a revision at each apply, and an import can restore a revision when no document was saved.
- [Policy content](policy-content.md#advanced-waf-policies) can use the document, the structured parts or both. The adaptor understands each part in each case.

### Staging, learning and updates

- **Staging.** Many parts, such as parameters, URLs and signatures, have a staging state and the date when staging started. The service or a person moves a part to enforcement after the readiness period. Staging is a field of the part, and the move to enforcement is a [mode control](application-schema.md#controls).
- **Learning.** The policy builder makes suggestions from traffic. Suggestions are a facet of the policy, which the device owns. A plan never accepts a suggestion in silence. A person can promote a suggestion to a change of the desired state.
- **Updates.** Updates of signatures, threat campaigns and bot signatures change observe-only objects. Reports show them separately from drift.
- **Events.** Request logs, incidents and their correlation are logs, read with a time range.

### Carriers and accounts

| Carrier | Who | Gives |
|---|---|---|
| HTTPS | The roles that the roles part permits | Each entity and task. The web server has rate limits, so the driver uses one pager for each collection. |
| asm over shell | Administrators | The same as HTTPS. One command carries a batch of requests. Through SSH with a bash login, `run util bash -c` with a tmsh login, or shell over REST. |
| tmsh `asm policy` | The roles that can use it | Only the lifecycle of a policy and its document |

- The WAF roles of the device, such as the web application security editor, are not tested yet. The roles part gets them from a lab run, as for the other roles.
- **Replication.** A device group has a separate setting for the replication of WAF policies. After an apply, the adaptor reads the activation on each member of the sync domain. Not tested yet.

## Configuration outside tmsh and REST

A study of the GUI code of 21.1.0.4 compared each configuration item that the GUI writes with the kinds of tmsh and iControl REST. Lab tests then checked each item that seemed to be missing. Two groups remain:

- **ZoneRunner.** The zones, views and resource records of the DNS module, and the options of its name server. The tmsh driver carries them through the shell. See [ZoneRunner through the tmsh driver](#zonerunner-through-the-tmsh-driver).
- **Items that only the GUI writes.** On 21.1.0.4, the metadata formats of PEM service chains. The tmui driver carries them. See [the tmui driver](#the-tmui-driver).

Every other item that the GUI writes is a kind or a field of tmsh and REST, a status that the device derives, or a legacy item that the GUI only reads or deletes.

**No iControl SOAP driver.** SOAP is frozen. It has no access policies, no newer protocols and no bot defense, and its Advanced WAF calls are an old subset. It gives ZoneRunner, but the shell gives that too. It gives none of the items that only the GUI writes. Its other unique calls are a notification of changes, which the drivers replace by reads, and the export of a private key, which the library does not want. A SOAP driver would add a protocol and a service to the attack surface, and close no gap.

### ZoneRunner through the tmsh driver

**Facts from the lab.** These were found on 21.1.0.4 with the DNS module provisioned.

- ZoneRunner keeps nothing in the device configuration files. Its state is the configuration file of the name server and the zone files in its folder. The UCS archive saves that folder, and configuration sync watches it.
- The ZoneRunner daemon owns the configuration file of the name server. It writes the file again in its own layout when it starts. It keeps the views and zones that were added while it was stopped.
- The daemon gives each view an access list with one loopback address, and puts that list first in the clients that the view matches. A request reaches a view only from the address of the view. From another address, an update gets the wrong view and fails.
- A dynamic update from the device itself adds and deletes records. The name server keeps the change in a journal, and the change stays after the daemon restarts.
- A transfer of the whole zone from the address of a view gives every record of the zone in that view.
- A change to a journal makes configuration sync restart the ZoneRunner daemon. One record change can restart it more than once.

**The kinds.** The ZoneRunner part of the catalogue declares `zonerunner/options`, `zonerunner/view`, `zonerunner/zone` and `zonerunner/record`. A record is a set of records with the same owner name and type in one zone and view, so one compare covers each set. The serial in the SOA record, and the signature records of a signed zone, are made by the device. They are state, not input.

**The carrier.** The tmsh driver runs the commands of the name server through `run util bash -c`, or any `ShellCarrier`, and gives each command as a plain operation with its native output. The commands are the standard tools of the name server, which the software image contains: `dig`, `nsupdate`, `named-checkconf` and `rndc`, and the start and stop of the daemon. The ZoneRunner codec in the adaptor builds each command, reads its output, and puts the commands of a change in order. Only an administrator has a shell, so the capability record of a partition role shows no ZoneRunner kinds.

| Operation | Commands | Fence and resolution |
|---|---|---|
| Read | The configuration file of the name server, in canonical form, gives the options, views and zones, and the address of each view. A transfer of each zone from the address of its view gives the records. | None |
| Change records | One dynamic update for each zone and view, sent from the address of the view. The name server applies one update completely or not at all. | Prerequisites in the update: each changed set must still have the values that the preview read. If it has other values, the update fails and changes nothing. |
| Change views, zones and options | Stop the daemon. Write the zone files of new zones. Write the configuration file, check it, and tell the name server to read it again. Start the daemon, and read back. | The digest of the configuration file, read before the change, as in [staging by digest](#staging-by-digest) |
| Move zone files | The native file calls of the shell, through `FileTransfer` | The digest of each file |

- **Delivery.** Each command is one tmsh request, so the transport reports `NotSent`, `MaybeDelivered` or `Answered` for it, as for a tmsh change. A record change after `MaybeDelivered` resolves by a read of each set. A change of views, zones or options after `MaybeDelivered` resolves by the digest of the configuration file and the state of the daemon. If the daemon is stopped, the adaptor starts it, then reads back.
- **No device transaction.** A ZoneRunner change is a unit of its own. It is never in a REST or tmsh transaction. In a [draft across drivers](#one-object-across-drivers), it runs as its own group, with a readback after it.
- **Sync groups.** Configuration sync copies the folder of the name server to the other members. The adaptor writes on one member and reads the others after the sync, as for other synced configuration.
- **Not tested yet.** Secondary, stub, forward and hint zones. A transfer from another server. Signed zones. That the GUI lists the views, zones and records that the shell made. A change through the GUI while the driver edits the configuration file. The driver stops the daemon for each such edit, so the daemon cannot write the file at the same time.

### The tmui driver

The tmui driver speaks the forms of the Configuration utility over HTTPS. It carries only the items that no other driver writes. The catalogue gives each such item the GUI as its only carrier, and `qualify` refuses a change to it when the session has no GUI driver.

| Item | Module | What the GUI does |
|---|---|---|
| The metadata formats of service chains | PEM | The GUI writes them. tmsh and REST have chains, hops and service functions, but no formats. |

- **Not GUI items on 21.1.0.4.** The ACME HTTP-01 setting of a virtual server is the field `acmev2-challenge` in tmsh and REST. The checkbox on the virtual server page sets that field, and makes no profile. The sFlow setting for FastHTTP has a GUI page, but the device refuses the save. No page shows destination users in a firewall rule, and tmsh and REST have users only in the source. The catalogue gives these two items no carrier.
- **Saved at once.** The Configuration utility saves the configuration after each change, as the WAF service does. A GUI save is thus in the saved configuration before the run ends.

- **Session.** The driver logs in through the login form, with a secret from the [resolver](secrets.md#the-resolver), and keeps the session cookie. Its operations mirror the GUI: get a page, and post a form with the token that the page gave. It returns the page and its form fields as they are.
- **Forms.** For each item, the GUI part of the catalogue gives the page, the form, the name of each field and the button. The part is generated from the GUI code of the build, and a lab save proves each entry. A page sends all its fields, so the GUI codec in the adaptor reads the page first and changes only the fields of the item.
- **Reads.** Where tmsh or REST shows the item, the adaptor reads it there. Where nothing shows it, the GUI codec reads the page.
- **Delivery and resolution.** Each save is one request, with `NotSent`, `MaybeDelivered` or `Answered`. After `MaybeDelivered`, the adaptor reads the item back and never sends the form again before the read. A save is never in a device transaction. In a draft across drivers, it runs as its own group.
- **No revoke.** Nothing revokes a save that the device got. A logout does not end the session: on 21.1.0.4, a form with the cookie of the old session still saves. The web server in front of the GUI gives each request a time limit: `request-timeout` of `sys httpd`, which an operator can change. Before it decides, the codec reads this limit from the device through REST or tmsh. A limit that it cannot read leaves the run in doubt. Until the limit has passed since the send, a readback that does not show the change leaves the run in doubt, with `bigip.tmui.pending`. After the limit, the same readback proves that the attempt is dead, and the run can send a new attempt.
- **Limits.** The GUI is the least stable interface. The GUI part is for one build, and `qualify` refuses a build that the part does not name. The driver follows no redirect to another host. The adaptor sends only the forms of the GUI part. A program that posts other forms through the driver makes a raw write, as the [rule for drivers](#layers) says.
- **Tests.** For each build, the static study runs again, and CI fails if the GUI writes an item that no part of the catalogue carries. A lab save of each item, with a read before and after, proves its entry.
- The WAF pages are not in the tmui driver. The [`asm` codec](#advanced-waf) carries everything that they write.

## Host integrations

A Terraform provider, an Ansible collection and other hosts are in their own repositories, as [reconciliation](reconciliation.md#external-controller-integration) says. They use the bindings in the same process: a Terraform provider uses the Go binding, and an Ansible collection uses the Python binding. A host can also use a versioned service that implements the same interfaces. Their schemas, options and documentation are generated from the catalogue, like the classes of each binding. Thus the coverage check also covers them. The generator writes into each host repository: `bigip-control-generate ansible <collection>` writes a module for each kind, with its documentation and options, and `bigip-control-generate terraform <provider>` writes the Go schema. Each host repository checks its generated files with `--check`, as the bindings do.

| Layer | Terraform | Ansible |
|---|---|---|
| Driver | Data sources for a REST route and a tmsh read. No resource writes through a driver: a native write that a host needs becomes a semantic operation of the catalogue. | Modules for a REST read and a tmsh read. No module writes through a driver. |
| Adaptor and model | A generated resource and data source for each manageable kind. Read is `observe`. Plan is `converge` and the preview. Apply qualifies the [stored preview](#writes) again. Import is the [`adopt`](reconciliation.md) of an existing object: a name binding and an ownership claim, with no change to its fields. Offline operations, such as parse, render and compare, are provider functions. | A facts module from `load`. A generic object module, and a generated module for each kind. Check mode gives the preview, and diff mode gives the redacted difference. |
| Planner and applications | A resource for an application document. Apply runs the plan as one [virtual transaction](#virtual-transactions) on each device, with its order of steps and its inverse. | A module for an application document, with the same plan |
| Estate | Data sources that read the estate definition | An inventory plugin that makes hosts and groups from the estate definition |
| Orchestrator and execution | A rollout resource that keeps the run ID. It uses an [estate transaction](#estate-transactions). After a timeout, it resumes the run. | A rollout module. With `async`, it gives the ID of the run that is not complete. |

- **Two planners.** Terraform orders resources from its own graph, and applies each resource separately. A resource for each object is one unit, with its own fence and guarantee. It thus loses the switch, the order of steps and the inverse across objects. The resource for an application keeps them, in one virtual transaction. Use a resource for each object only where these are not necessary.
- **A stable request ID.** The host makes the request ID from what it knows before it starts: the resource address and the digest of the planned change in Terraform, and the play, the host, the task and the digest of the planned change in Ansible. A request ID is for one preview, so a later change of the same task gets a new ID. The core admits the run with this ID before the first effect, and keeps a worker record with it. Thus a process that stops before it returns a result, or before it writes its private state, loses nothing: the next process with the same ID finds the same run, and never submits again.
- **In doubt.** A host never sends a write again after `InDoubtError`. Terraform keeps the run ID in the private state of the resource and returns an error. The next plan or refresh calls `adaptor.run(id)`, then `run.outcome()`, before it compares. Ansible fails the task with the run ID, and the next run gets the outcome of that run first. Private state and the task result only locate the run faster. The worker record with the request ID is the proof.
- **Proof before the hosts write.** Test that a provider and a module that stop at each point find the run again: before admission, after admission, after the submit, and after the result but before the state. A host decides on a second try only from the [retry class](errors.md#retry-classes) of the error. It never retries because an error matches a built-in timeout or network type, as a retry helper of a framework does. `IntegrityError` stops the host, and it changes no state.
- **Apply cycles.** A WAF policy, an access policy and an LTM policy draft are desired state, as in any program. A host has no apply resource and no apply option. The [activation setting](#each-kind-in-the-switch), `copy` or `in-place`, is an attribute of the application: `tx.activation(key, mode)` for each owner.
- **Audit.** The host gives the `audit` policy as a setting of the provider or the module. The default is `on-recovery`.
- **Processes.** A Terraform provider is one process for one run. An Ansible module is one process for each task on each host. Both need the native library in the same process. Ansible also needs [shared sessions](#errors-calls-and-sessions). The Terraform registry takes one provider binary for each platform. The provider links the SDK into that binary.
- **Names.** F5 publishes a Terraform provider and an Ansible collection for BIG-IP. These hosts use a provider name, a collection namespace and resource names of their own, so that a person cannot confuse them.
- **Hosted at scale.** The estate planner, the release planner, the validator, the coordinator, workers and evidence collectors can each be called alone. Admission, claims, use of permits, outbox records and progress stay in one boundary of consistency. A message from a queue does not authorise an effect alone. Workers can be partitioned by authority or management network, with fair scheduling, shared rate limits and bounded ready sets. IPAM domains, shared distributors, capacity and external ownership can make conflict scopes across partitions. Admission keeps them, and explains the contention.
- **Host semantics.** Terraform uses its own meanings for omitted, unknown, null and computed values, with explicit managed paths. A secret input can be a write-only argument, with a separate version that shows a change. Ansible check mode is the pure preview, and `async` resumes by run ID. A Kubernetes controller owns its watches, its schedule and its status.
- **Batches.** A narrow conflict key is preferred to a key for the whole authority. A batch of several requests in one switch and one sync comes only after the contract of one unit is proved, and only when compatibility, isolation and failure behaviour qualify for the full group. Each plan keeps its claims, approvals and attribution.
- **Writes.** A host can change a device only where `qualify` permits it. Until the capability records include more writes, the hosts are mostly for reads, previews, import and check mode.

## f5q-rs

f5q-rs keeps its language, its evaluator and its functions. It reads views from the adaptor through this interface:

| f5q-rs needs | From |
|---|---|
| Modules, kinds and fields with labels | The compiled catalogue through `describe` |
| An ordered map of fields, which includes records and lists | `Object::field` and `FieldState` |
| A reference that resolves, or that keeps the name and the reason | `Link` and `Target::Missing` |
| Forward and reverse links with their field | `links`, `used_by_field` |
| Links in iRules | `Via::Code` |
| Several files as one namespace | One view from many files |
| Text edits that keep the rest of the text | `Input::span` from the text reader, and tmsh text from `bigip-conf` |
| Rename | `Draft` |

Its own kind table and the projection function for each kind go away. f5q-rs also reads views from REST and tmsh, because the adaptor gives them.

## Tests

| Level | Test | Data |
|---|---|---|
| Transport | A fixture transport gives recorded replies to each driver | Requests and replies in `fixtures/` |
| Driver | Requests are correct. Replies, errors and delivery have the correct class. | Recorded REST replies, tmsh output and archives |
| Model | Normalisation gives the same result a second time. Queries, drafts and the order of steps. | Cases generated from the catalogue |
| Adaptor | The equivalence cases, for each source and each fixture | One configuration in every form: SCF, UCS, REST replies and tmsh output |
| Bindings | The same request gives the same result in every language. The same failure gives the same error type, fields and cause chain. | `bindings/tests` and the shared expected results and error fixtures |
| Live | Reads, and the qualified writes, on lab devices | Results stay in a private location |
| Advanced WAF | Coverage of the GUI. Entity reads, the policy document and each carrier give the same view. | Lab captures, which stay in a private location |
| Apply cycles | For each cycle: store, apply, a lost reply at each point, foreign pending changes, an apply by the device, and the inverse. Each gives one apply and a known activation. | Lab runs for the WAF policy and the access profile |
| Layers | The CI check of dependencies | The figure on this page |
| Hosts | A host plan gives the same preview as the binding for the same draft | The fixtures of the adaptor |

## Order of the work

### First, one vertical slice

The first complete path is a change of a pool member. It settles the packages, the API and the ABI together, and the layout and the generation of code follow the boundaries that work.

- Load the same pool from an archive, REST and tmsh into canonical observations.
- Carry a typed edit of the member ratio through the pure preview, a live qualification, durable admission, a protected submission and the verification.
- Include a codec whose encoding widens the write to the whole pool. The preview shows that to the direct caller and to the estate planner, and the worker enforces the approved scope.
- Prove a safe refusal for an incomplete baseline and for an overlapping writer. Resume the first attempt after a lost reply.
- Run the same member edit from an estate stage too. The application asks the estate for a candidate, the estate checks its rules on the adaptor preview, and the worker gets the approved work with the same inputs.
- Run it from Rust and from one installed binding. In the binding, an [`ObservationSource`](#sources) of the customer gives the pool from a fixture, and its view and preview are equal to those of the built-in sources. The write goes through the REST driver.

Fixes for exposure of credentials, an unsafe retry class and a changed error path do not wait for the new design. The installed APIs are verified before their code is replaced. A native path that is qualified now stays for its callers during the move. A new checked route for a family of resources opens when its operation and guarantees qualify. Compatibility entry points stay until the callers that this design covers pass on the new path.

### The steps

Each step ends with a test that proves it. Push in the order bigip-archive-rs, bigip-conf-tree-rs, bigip-conf-rs, bigip-control-rs, f5q-rs, because each pins the one before.

| Step | Repositories | Done when |
|---|---|---|
| 1. Layout | bigip-control-rs | The packages and the binding folders have the layer names. Each driver takes its transport through an interface in `bigip-transport`, and shell over REST is a transport package. The CI check of dependencies passes. No behaviour changes. |
| 2. Archive | bigip-archive-rs, bigip-control-rs | One function in `bigip-archive` opens every format. The archive driver is a thin package over it, with one transport interface. Each file keeps its scope. |
| 3. Values, state and links | bigip-conf-tree-rs, bigip-control-rs | The five current kinds use the new values. The estate uses the address and endpoint values of `bigip-object`. The tmsh quotes have one implementation. The equivalence cases pass for archives and REST. |
| 4. Catalogue | bigip-conf-tree-rs, bigip-control-rs | The compiler builds every part into one file. The current catalogue files, the LTM schema and the list of approved writes are in it. `load` accepts every catalogued kind, and a generic object shows its fields. The codecs for the five current kinds come from the maps. The model part gives the replacement and device facts, and the schema version of each kind. The format holds every part of the table above from the first build, before a pack fills it: the cycle part, composite fields, presets, display names and the effects of a switch. |
| 5. tmsh | bigip-control-rs | SSH and shell over REST make the same view as REST and archives, for every fixture. |
| 6. Queries and order | bigip-conf-tree-rs, bigip-conf-rs | The indexes and the operations above. The order from links is in `bigip-object`, and `bigip-conf` and the planner use it. The text reader has a public interface for tmsh output. The older graph goes when bigip-conf no longer uses it. |
| 7. One model | bigip-control-rs | The parallel readers and kind lists are gone, and so is the TLS text reader. `object_to_scf_stanza` is gone. The TLS findings read views, and an archive gives the same certificate fields as REST. The planner reads through the adaptor. |
| 8. Writes | bigip-control-rs | The planner gives semantic operations, and the REST, tmsh and Declarative API codecs encode them. Capability records replace the list of approved writes. The typed writes go through this path. `converge` and `Pending`, stored previews, writes in parallel, the journal interface and secret versions. |
| 9. Bindings | bigip-control-rs | Generated classes in every language. The protocol carries the catalogue digest and full values. Go uses the native library when it is loaded. The host generators make the Terraform schema and the Ansible options from the catalogue. |
| 10. f5q-rs | f5q-rs | This step comes after the other steps, as a separate migration. f5q-rs reads views from the adaptor, and takes its archive from bigip-archive-rs. Its tests pass on archives, REST and tmsh. |
| 11. Statistics | bigip-control-rs | The tmctl and tmstat drivers, and the tmstat part of the catalogue. Samples from REST, tmsh, tmctl and tmstat join to the same objects, and the equivalence cases pass for each. The typed readers for timing and connections read samples. |
| 12a. Access | bigip-control-rs | The SSH transport uses the exec command for a tmsh login shell, with an exit status. Sessions read their roles. The roles part of the catalogue, `Grants`, `qualify` by role, partition saves, and mechanism selection by role. Shared sessions, and the resolver for supplied secrets. Lab tests for each role pass. |
| 12b. Content and files | bigip-control-rs | Content forms in the catalogue, with evidence from a lab write of each text field. The tmsh merge from input. `FileTransfer` in the adaptor, over the native file calls of REST, SFTP and the shell, source URLs served by the agent, and the artefact operations. Lab tests for an administrator and a partition role pass. |
| 12c. Transactions | bigip-control-rs | Units, attempts, receipts and outcomes. Fences and tokens in REST and tmsh transactions, staging by digest, and `resolve`. Lab tests drop the connection at each point, restart the REST service and run two attempts at the same time; each gives one commit and a known outcome. The tests include a WAF bulk task and an access apply, sent as plain REST requests. A bulk task that the device finished after the connection dropped resolves as committed. An access apply resolves by its task or its attempt mark, never by its active generation alone, and is never sent again. |
| 12d. Apply cycles | bigip-control-rs | The cycle part of the catalogue, with records for the access profile and LTM policy drafts. The drivers give the cycle operations of the table above. The planner adds the apply steps, and the executor resolves each apply by its receipt. A revision proves only progress. The access kinds load with their activation. The tests of apply cycles pass on a lab device. |
| 12e. Advanced WAF | bigip-control-rs | The `asm` codec over the iControl REST driver, through HTTPS and over the shell. The WAF part of the catalogue, generated from the entity schema of 21.1.0.4, with reviewed links, keys and rules. `asm/policy`, its parts and the WAF kinds load and compare from each carrier and from the policy document. The bulk task as the unit of a WAF change. The WAF record of the cycle part, and the apply cycle with its readback and inverse. The coverage test of the GUI passes. Lab writes by an administrator pass. |
| 12f. Virtual transactions | bigip-control-rs | `device.transaction()`: prepare, switch, finish. Locks, staged copies of WAF policies and access profiles, LTM policies in two steps, and the effects of the switch in the catalogue. A lab test changes a WAF policy, an access profile and a virtual server in one transaction, and drops the connection in each phase. A fenced switch that publishes an existing LTM policy draft, and fails on its fence, leaves the published policy and the draft unchanged. |
| 12g. Estate transactions | bigip-control-rs | `estate.transaction`: prepare on each device, the decision in the journal, the switches, and the policies `revert`, `hold` and `retry`. A traffic commit point through the DNS module. A lab test with two devices stops the coordinator before and after the decision. |
| 12h. Retries and errors | bigip-control-rs | The retry classes in the catalogue, a `RetryPolicy` in each `Call`, and second tries in each driver. One public `Error` with the taxonomy, and its native form in each binding from the error part of the catalogue. The current protocol codes, `Class` and the Python exceptions map to it. Fault tests of the transport and one table of error fixtures for every binding. |
| 12i. Across drivers | bigip-control-rs | Reads join facts from more than one driver. A draft that needs tmsh and REST runs as ordered groups, with a readback after each. |
| 12j. ZoneRunner | bigip-control-rs | The ZoneRunner part of the catalogue, and its codec over the tmsh driver. Options, views, zones and records load and compare. Record changes go as dynamic updates with prerequisites, and changes of views, zones and options with the digest of the configuration file. Lab tests by an administrator pass, with the DNS module provisioned, including a dropped connection during each kind of change. |
| 12k. The tmui driver | bigip-control-rs | The tmui driver and its codec, and the tmui part of the catalogue for 21.1.0.4, with a lab save of each item. The static study runs in CI. A lab test drops the connection during a save, and the next run reads back and sends nothing again. |
| 13. Hosts | New repositories for the Terraform provider and the Ansible collection | The provider and the collection read, preview and import the five current kinds, on fixtures and on a lab device. A host plan gives the same preview as the binding. Writes follow steps 12c to 12h: a lab test drops the connection during a Terraform apply and an Ansible task, and the next run resolves the receipt and sends nothing again. |

The vertical slice comes before step 1, and step 1 then moves code to the boundaries that it proved. Steps 2, 3 and 4 can run in parallel. Transactions across drivers, in steps 12c, 12f and 12i, need the contracts of the unit, recovery and lifecycle first, and the codecs of each policy before a plan can cross policies. Steps 12d and 12e need step 12c, and the virtual transactions of step 12f need both, because they stage and apply copies of WAF policies and access profiles. Steps 12j and 12k need steps 5, 12a and 12c, and the ordered groups of step 12i. Step 8 needs the fences of step 12c. Until then, a typed write keeps the refusal of an unprotected write, as `ensure` does now.

### The owner of each contract

| Contract | Owner, and the pages that change with it | Done when |
|---|---|---|
| Archive and object semantics | bigip-archive-rs for input and provenance. bigip-conf-tree-rs for typed objects, the parser, the graph and indexes. bigip-conf for offline work. One home for the order of steps, which offline tools and live planning both use. | Each source gives the same typed facts where it covers them. Opaque content, aliases, origins and references stay. |
| Catalogue and native mappings | One owner for each semantic ID. A versioned native mapping and evidence record for each operation and route. Compiler inputs, public packs and private evidence stay apart. | A pack from another author extends the registry. Routes with partial coverage still work. The preview shows each side effect and each operation that is not qualified, with a [reason](api/adaptor.md#why-something-is-unavailable). |
| Adaptor and operations | The bound appliance, the pure preview and the source interfaces in the adaptor. Protocols, carriers and codecs behind its registry. One [operation contract](api/adaptor.md#operations-and-their-effects). | A direct call and an estate plan agree on the edit, the physical footprint, the guarantees that are not available, and the checks. |
| Execution and errors | Admission, claims, attempts and recovery in `execution`. The journal implements the store. One problem and outcome model across drivers, API, ABI and workers. | The attempt is recorded before a possible effect. Fault injection gives attributed effects or honest doubt, exclusion of a late worker, redaction, and a restart from a durable handle. |
| Policy lifecycle and secrets | Facts in the packs and worker bindings, strategy in the planner, approvals in admission, the value resolved at its use. | Stored and serving evidence are separate. No secret is in a plan, a status or an error. |
| Estate and application | The estate definition works alone. Placement, release, naming and validation have explicit contracts on portable inputs. Stage plans go through placement and the estate policy that knows the effects. | Built-in and customer release policies use one pipeline. A custom kind, allocator, control mechanism and external executor pass the same validator. |
| Installed APIs and hosts | The C ABI, the protocol and the native code on the correct side of each boundary. | An installed consumer in each language uses the extension ports. The same plan runs locally or on a remote worker, and can be inspected after a restart. |

### Conflicts that are closed

| Conflict | Decision |
|---|---|
| A pure preview, an effectful prepare | `preview` is the pure verb in every layer. `qualify` can read. A stage, a lock and a submission need admission and a durable handle. |
| A copy, atomic traffic, one estate outcome | The application or the operator chooses between qualified strategies. An atomic claim needs one native switch path, and serving and convergence have their own proof. An estate decision can leave effects of a participant unresolved. |
| Missing proof, an implicit apply or a fallback | Unknown coverage, revision semantics or support of a carrier or principal stay blockers. Implicit effects are expanded before approval. A write that was possibly delivered is inspected on its first attempt. A field of an access profile without evidence is inside the cycle: the adaptor applies after a change of it, and reports its activation as not verified until a lab test proves it. |
| An equal state, ownership or a retry | An equal state can satisfy the request. It does not prove a create by this run, or a right to delete. Protection is taken again with new tokens, never only because a lease expired while an earlier submission can still arrive. |
| Artefacts and protected input | The transfer and the operation that uses it qualify together. An equal size is not proof. |
| A journal for each live write | Every live write has a durable journal. The one-device API uses a local journal. |
| Rename by move or by copy | Both are [qualified strategies](object-model.md#rename). |
| Names, runtimes and migration | Package names come from the public imports. The support matrix lists the languages, compiler floors and callback modes. Each language calls the SDK in its own process through its native binding. The browser uses the WebAssembly module. The ABI and the interchange format have separate versions. Use installed tests to check compatibility when a runtime floor or a native binding changes. |

### Proof that stays open

Each capability records the build, the role and the scope of its principal, the transport, the fixture, the operation, the native commit or receipt, the observations and the confidence. It holds the positive evidence and the expected refusal. Until a test shows them, these stay limited support: per-request access policies and the activation of profile fields, WAF inheritance and replication, TLS keys other than software keys, saves of a scope, fences for roles with fewer rights, and recovery across a failover or a restore. New lab evidence goes in the private evidence store. A fixture outcome, a live capability and a supported installed binding are three separate claims.

Set the package names, source format, codec generation, runtime floors and native binding interfaces before you generate the bindings. Check each decision with an installed test. A driver case that is not resolved ships as an explicit limit.

### Milestones

Each milestone gives its contract change, its code, tests that repeat, and an evidence record for each new live guarantee. A lab capture proves only the combination that it recorded.

1. **Freeze the contracts.** One lifecycle and vocabulary across the layers, errors, adaptor API, application schema, naming and execution pages. Portable operation and effect records, footprints, negative capabilities, durable submission, policy evidence, and registration and lifetime of providers. The connected session path, ABI negotiation and the protected resolver callback, before the broad live API is generated.
2. **One vertical read and write**, as [above](#first-one-vertical-slice). Partial reads, aliases, a wider native footprint, overlapping units, a lock taken again after it went old, a late submission after cleanup, lost replies, cancellation, and recovery in a new process.
3. **The operation contract across shapes of effect**, by the [breadth matrix](api/conformance.md#breadth-of-operations): edits of a shared table, a checked install of an artefact with a switch of its reference, a task outside the configuration, and a save or sync of a scope. A declaration that overlaps a direct edit, one mixed-driver path that qualifies and one that is refused. Rename as the case of reverse dependencies.
4. **One mixed-driver policy release.** Stage an LTM draft, stage and apply a WAF copy or an access profile, publish and switch through one qualified path, and verify the population that serves. Foreign edits, an apply by the device, no common switch path, operations with secrets, a lost start of a task, an incomplete readback and a qualified revert. A publish of a prepared draft in the switch, so the name stays. One edit of the source of a firewall rule goes from Rust, from one installed binding and from an estate stage. Test it in automatic and on-demand mode, with a shared context that the read did not cover, and on a route that qualifies and one that does not. Each path gives the same edit, footprint, compiled effects, blockers and run states.
5. **One customer estate extension.** A `VipPool` kind, a placement rule, a fixture allocator and a brownfield naming policy, from Rust and one binding. See [the application and the estate](planning.md#the-application-the-estate-and-the-adaptor).
6. **The installed language packages.** In each one: a native source or transport, a rule, and a deployer or secret provider. Static refusal of wrong links where the language can, and at run time elsewhere. Navigation with no I/O, teardown and reentrancy of callbacks, redaction, cancellation with a run that resumes, and unknown states. Equality and hash of endpoints across layers, retry classes of a partial batch, a sentinel credential through formatting, serialisation, stacks and error chains, and an ABI that does not match.
7. **Both layer boundaries at estate scale.** The [same-service fixture](planning.md#prove-both-boundaries-with-one-service), with a replaceable release strategy and operation provider. Independent peers, a group that needs evidence of sync, and a delegated DNS or allocation. A new coordinator before and after the durable decision. Verify the cohorts that serve, bounded dispatch of work, and a compensation that keeps unresolved dependencies.

## Decisions that are open

| Question | Options | Proposal |
|---|---|---|
| Where the parts of the catalogue live | All in bigip-conf-tree-rs, all in this repository, or split by who reads them | Split: format, compiler, model and tmsh parts in bigip-conf-tree-rs; the other parts here. See [the catalogue](#where-the-parts-live). |
| How much of each codec is generated | All of it, or the maps only with code for each difference | The maps, with a catalogue entry for each difference that needs code |
| Facts for the public packs | Public F5 tables and reviewed packs only, or also data from the iRules registry under a licence that permits it | Public tables and reviews. Data from the registry would need a licence change from its contributors. |
| `Raw::Json` in `bigip-object` | A `serde_json` feature, or conversion to `Block` in the REST source | Conversion in the source, so the model stays on the standard library |
| A package for each layer | As shown, or modules in fewer packages | A package for each layer |
| Saving a partition through REST | Name the partitions in the options of the save, or use tmsh for the save | Name them: `POST /mgmt/tm/sys/config` with `{"command":"save","options":[{"partitions":"{ P }"}]}`. On 21.1.0.4 it writes only the file of that partition. The scope rule is the one of tmsh. |
| Remote roles from LDAP, RADIUS or TACACS+ | The same `Access` from the role that the device gives, or a separate model | The same `Access`. Not tested yet. |
| A driver for the Configuration utility | A driver that reads the WAF pages, or none | None. The pages are a client of the WAF service. See [Advanced WAF](#advanced-waf). |
| Atomic WAF changes | Separate requests, the bulk task of the WAF service, or the transaction calls of its local interface | The bulk task, one for each policy, then one apply. A lab test showed that the service rolls back the whole task. |
| Fields of an access profile outside the cycle | Apply after each change of the profile, or test each field | A field without evidence is inside the cycle, so the adaptor applies. Test each field in the lab to remove applies that are not needed. |
| Per-request policies and policy sync | Model them as parts of the access cycle, or as cycles of their own | Not tested yet. Test them before the access pack writes them. |
| Rules that the WAF service checks in code | Review each rule as data, or rehearse each plan on a lab device | Review each rule that the GUI exposes. Until a rule has a review, `qualify` says that the device checks it. |
| WAF policies in archives | Read the policies from a UCS archive, or only from the device | Find in the lab what a UCS archive holds for WAF. Until then, WAF reads need a device. |
| A field that leaves the configuration of a host | Clear it to its default, or stop managing it and keep its value | Both, through `managed` in `converge`. Terraform clears it, because a resource manages all fields of its schema. Ansible stops managing it, because a task manages only the options that it gives. |
| Go in the same process for the built-in drivers | The bridge for each call, the native library for every driver in the Go binding, a Terraform provider in Rust, WASI under `wazero`, or a versioned service | The native library for every driver, with prebuilt static libraries for each platform. A provider in Rust would lose the Terraform plugin framework and its test tools. The Rust core as WASI under `wazero` would give a Go binary with no cgo, but it is not tested, and it is qualified alone before a release offers live transport and provider parity through it. A versioned service is the other option. |
| A fence for an application editor | A record in a data group that the provider made, if a record that exists makes the transaction fail | Test it. Otherwise these units have the guarantee `PerStep`. |
| The activation of an attached WAF policy | `copy` loses learning data; `in-place` is not atomic | `copy` by default; `in-place` for policies that learn |
| Lock lease | Long enough for the prepare of a WAF copy and the switch; a short lease frees a footprint sooner after a failure | A setting of the release, with a default of 10 minutes |
| The name and folder of fences | A data group in the partition of the unit, with a prefix that the configuration authority sets | One setting for each authority, as the execution contract says |
| Spelling | `adaptor` or `adapter` | `adaptor` in prose, packages, types and bindings. Use the same spelling in design pages and URLs. |
