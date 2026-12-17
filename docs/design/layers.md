# Layers, the adaptor and the model

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Appliance adaptor](api/adapter.md) · [Object model](object-model.md) · [Shared catalogue](shared-catalogue.md) · [Application schema](application-schema.md) · [Native types](native-types.md)

The other design pages tell what the library does. This page tells where each part lives, which types carry the data between the parts, and the order in which the code gets there. It also changes the layout of this repository, so that each layer has one place.

**Status: draft.** The [decisions](#decisions-that-are-open) at the end are not made.

## Why the code must change

The designs give one adaptor, one object model and one catalogue. The code does not do this yet.

| Design | Code now |
|---|---|
| One model for every object, every driver and every binding | Five models. A view, a second graph of text nodes, typed configuration records with their own projections, observations keyed by a closed list of ten kinds, and a set of handles in each language. Seven different words for a kind. |
| Kinds, fields and links come from the [catalogue](shared-catalogue.md#sources) | A schema written by hand for five LTM kinds. `load` refuses every other kind. |
| Nine [shapes](application-schema.md#shapes), and [link settings](application-schema.md#links-with-settings) | Five scalar values. No record, list, map, choice or table. A link has no settings. Fields that the schema does not describe become text, which a program cannot read. |
| Every source gives the [same result](api/adapter.md#equivalence-cases) | Only native REST and archives make a view. tmsh over SSH or REST makes none. One `load` gives a different set of objects for each source. |
| Absent, empty and unread are [three observations](api/adapter.md#equivalence-cases) | A view cannot tell them apart. |
| Statistics are a facet of each object, from [every driver that has them](#statistics) | A typed reader for each case: iRule timing, connections, the version and the log. Other statistics are plain JSON or text. No catalogue of statistics, no units, no counters with rates, and no tmctl or tmstat driver. |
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
  rest["iControl REST driver"]
  tmsh["tmsh driver"]
  declared["Declarative API driver"]
  tmctl["tmctl driver"]
  tmstat["tmstat driver"]
  archived["Archive driver"]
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
  declared --> rest
  shellrest --> rest
  tmsh --> ssh
  tmsh --> shellrest
  tmctl --> ssh
  tmctl --> shellrest
  tmstat --> files
  tmstat -.-> ssh
  tmstat -.-> archive
  archived --> archive
  archived --> files
  archived -.-> ssh
  archived -.-> rest
  adaptor --> rest
  adaptor --> tmsh
  adaptor --> declared
  adaptor --> tmctl
  adaptor --> tmstat
  adaptor --> archived
  adaptor --> tree
  adaptor --> planner
  planner --> object
  application --> object
  orchestrator --> planner
  orchestrator --> application
  orchestrator --> estate
  orchestrator --> execution
  execution --> object
  facade --> adaptor
  facade --> orchestrator
  facade --> conf
```

The arrows show dependencies, and the dotted arrows are optional features. Secrets and the profiler are services that more than one layer uses. They are not in the figure.

| Layer | Does | Does not |
|---|---|---|
| Model | Kinds, names, values, links, views, drafts, queries, the order from links, the compiled catalogue | I/O. It uses only the Rust standard library. |
| Archive | Opens UCS, QKView and SCF files, decrypts them, and gives each configuration file with its scope | Parse configuration |
| Text reader | Changes configuration text into model input, with the position of each field | Decide which fields are links. The catalogue does that. |
| Render and validate | Changes objects and steps into tmsh text, validates it and removes secrets | Read a device |
| Transport | Carries the requests of one driver, with trust, limits and deadlines. Each driver sits on a transport. | Know the meaning of the requests that it carries |
| Driver | Speaks one native protocol: iControl REST, tmsh, the Declarative API or an archive. Returns native replies. | Know links, kinds or the model. A driver gives JSON, tmsh text or configuration files. |
| Adaptor | Binds drivers and archives to the model. `load`, `observe`, `scan`, facets, `describe`, `compare`, `prepare` and `qualify` for one device. | Own a plan for more than one device |
| Planner | Pure functions for one authority: differences, the [order of steps](object-model.md#the-order-of-steps), previews and inverses | I/O |
| Applications | Application documents, packs, expansion, naming and ownership | Placement |
| Estate | The [estate definition](estate-definition.md): devices, traffic, placement and rules | Start a connection |
| Orchestrator | Estate and release plans, rollouts, retirement and the decision function | Speak to a device. It uses the adaptor through its interfaces. |
| Execution | The checked executor, the store, workers, the journal and the fixture backend | Plan |

**Rule for drivers.** No public type above the adaptor names REST, tmsh, SSH, HTTP status or a native transaction ([adaptor](api/adapter.md#how-to-bind-a-driver)). A driver is still a public layer. A program that wants raw tmsh or a REST route uses the driver directly.

### Transports under each driver

The interface of each transport is in `bigip-transport`, which holds interfaces, limits and deadlines and no implementation. A driver takes any value that implements its interface. The program or the adaptor selects that value. A transport can use another driver, so one protocol can travel inside another.

| Driver | Transport interface | Transports |
|---|---|---|
| iControl REST | `HttpExchange`: send one prepared request, get the status, the headers and a bounded body | HTTPS |
| tmsh | `TmshCarrier`: run one tmsh request that the driver prepared, get the complete output and the exit evidence | SSH with a tmsh login shell. Any `ShellCarrier`, which runs `tmsh -q -c` with the request. |
| tmctl | `ShellCarrier`: run one command line in the shell of the device, get the output, the error output and the exit status | SSH with a bash login. Shell over REST, which sends the command through the utility endpoint of the iControl REST driver and reads the status trailer. |
| tmstat | `ByteSource` | A segment file through SFTP. The snapshots that the device keeps. A segment in an archive, through `bigip-archive`. |
| Declarative API | The authenticated session of the iControl REST driver | iControl REST over HTTPS |
| Archive | `ByteSource`: give the bytes of one file, with a limit | A local file or bytes in memory. SFTP through the SSH transport. A file download, which the iControl REST driver supplies. |

- **Shell over REST** is a transport package of its own. It was the tmsh over REST transport, and the code now already runs tmsh through the shell. It depends on the iControl REST driver, which runs on the HTTPS transport. The tmsh and tmctl drivers do not know which transport they have. Thus SSH and REST give the same replies, as the [workspace](workspace.md#driver-and-transport-contracts) requires.
- **tmctl** has no tmsh or REST command, so it needs a shell. An account with only a tmsh shell cannot use the tmctl driver. The capability record of the account shows this.
- **The tmstat driver** reads the statistics segments as files, without a process on the device. Thus it can also read a segment that was saved earlier.
- **The archive driver** is a thin package over `bigip-archive`. It gets bytes from its transport, gives them to `bigip-archive`, and returns the configuration files with their scope and provenance. All format, decryption and limit logic is in `bigip-archive`.
- **The Declarative API** uses the login, the refresh and the classification of errors of the iControl REST driver. It has its own requests and replies.
- The packages make no loop. Drivers and transports depend on `bigip-transport`, not on each other. The exceptions are a package that uses a driver of another protocol: the shell over REST transport and the Declarative API driver depend on the iControl REST driver. In the figure, an arrow from a driver to a transport shows the transport that the driver uses at run time.

## Where each part lives

### Other repositories

| Repository | Package | Owns |
|---|---|---|
| bigip-archive-rs | `bigip-archive` | Containers and formats: UCS, QKView, SCF and encrypted UCS. Limits on input and expanded size. The scope of each file: base, user, partition or scripts. The digest of the source. One function opens any format and gives a `ConfigSet`. |
| bigip-conf-tree-rs | `bigip-object` | The model: `Kind`, `ObjectRef`, values, links, views, drafts, indexes and queries. It loads the compiled catalogue. |
| | `bigip-catalogue` (new) | The catalogue format and compiler, and the model and tmsh parts. See [the catalogue](#where-the-parts-live). |
| | `bigip-conf-tree` | Configuration text to model input, with positions. Links in iRules through the iRules analyser. The older graph and typed records go away when nothing uses them. |
| bigip-conf-rs | `bigip-conf` | tmsh text from objects, drafts and steps. Validation, redaction and transformation. |
| bigip-control-rs | the packages below | Transports, drivers, the adaptor, the planner, applications, estate, orchestrator, execution, secrets, profiler and the bindings |
| f5q-rs | `f5q-query` | The query language and its evaluator, on the views of the adaptor |

### This repository

```text
crates/
  transports/
    core/        bigip-transport     the interface of each transport, limits, deadlines, trust
    https/       bigip-transport-https      HTTPS exchange
    ssh/         bigip-transport-ssh        SSH exec, tmsh login shell, SFTP
    shell-rest/  bigip-transport-shell-rest the device shell through the iControl REST driver
    file/        bigip-transport-file       a local file, or bytes in memory
  drivers/
    rest/        bigip-driver-rest   iControl REST: login, routes, objects, collections,
                                     statistics, transactions, tasks, files
    tmsh/        bigip-driver-tmsh   tmsh list, show and change
    tmctl/       bigip-driver-tmctl  tmctl tables, columns and rows
    tmstat/      bigip-driver-tmstat statistics segments read as files
    declared/    bigip-driver-declared   the Declarative API
    archive/     bigip-driver-archive    a thin package over bigip-archive, and the fields
                                         that only the files of an archive hold
  adaptor/       bigip-adaptor       Appliance, sources, load, views, facets, describe,
                                     compare, prepare, backup, TLS findings
  planner/       bigip-planner       differences, order of steps, previews, inverses,
                                     Declarative API plans
  application/   bigip-application   application documents, packs, naming, ownership
  estate/        bigip-estate        estate definition, placement and traffic
  orchestrator/  bigip-orchestrator  estate and release plans, rollouts, decision function
  execution/     bigip-execution     checked executor, store, worker, fixture backend
  journal/       bigip-journal       encrypted local store
  secrets/       bigip-secrets       secret values and resolvers
  profiler/      bigip-profiler      timing and connection samples, replay, disassembly
  control/       bigip-control       the one package that Rust users import
bindings/
  protocol/      requests and replies, in one module for each layer
  bridge/
  <language>/    one folder for each layer, with the same names
catalogue/       REST, Declarative API, adaptor, capability and binding parts
```

A package for each layer changes the rule in the [workspace](workspace.md#directories-and-dependency-direction), which permits a package only for a large dependency, a portable part or an interface that other people implement. Each layer here has at least one of these reasons, and the names make the layers visible.

`bigip-control` exports one module for each layer: `transport::{https, ssh, shell_rest, file}`, `driver::{rest, tmsh, tmctl, tmstat, declared, archive}`, `model`, `adaptor`, `planner`, `application`, `estate`, `orchestrator`, `execution`, `secret` and `profile`.

### How the code moves

| Now | Goes to |
|---|---|
| The `Transport` interface in `bigip-device/transport.rs` | `transports/core`, as `HttpExchange` |
| The HTTPS implementation in `transport.rs` | `transports/https` |
| The session, exec, shell and SFTP code in `ssh.rs` | `transports/ssh` |
| `managed/tmsh/rest.rs` | `transports/shell-rest` |
| The `TmshTransport` and `ChangeTransport` interfaces | `transports/core`, as `TmshCarrier` and `ShellCarrier` |
| `api.rs` `rule_timing`, `connections` and the statistics shape in `managed/rest.rs` | `drivers/rest` for the requests. The adaptor reads them as [statistics](#statistics). |
| `api.rs`, `api/*`, `routes*`, `response.rs`, `managed/native.rs`, the REST parts of `appliance.rs`, `appliance/artefacts.rs` and `secrets.rs` | `drivers/rest` |
| The rest of `managed/tmsh*`, the tmsh parts of `secrets.rs` | `drivers/tmsh` |
| `declared.rs`, `declared/session.rs` | `drivers/declared` |
| `declared/plan.rs`, `declared/compare.rs` | `planner` |
| `declared/rehearsal.rs` | `execution`, as a fixture |
| Format detection, limits, decryption and the digest in `archive.rs` | `bigip-archive` |
| The rest of `archive.rs` | `drivers/archive` for opening, `adaptor` for the source |
| `load.rs`, `managed.rs`, `managed/session.rs`, `backup.rs` | `adaptor` |
| `certificate_files` in `tls/files.rs` | `bigip-archive`. It opens the archive a second time with its own limits now. |
| The rest of `tls/files.rs` | `drivers/archive`, as the codec of the certificate fields. See [certificates and keys](#certificates-and-keys). |
| The findings in `tls.rs` and `tls/profiles.rs` | `adaptor`, as an analysis that reads a view |
| `tls/text.rs`, `tls/rest.rs`, the readers in `tls/profiles.rs` | Removed. Certificates, SSL profiles and cipher groups are catalogue kinds. |
| `managed/tmsh/words.rs` | The tmsh quotes go to the text reader in bigip-conf-tree-rs. The shell quotes go to `transports/ssh`. |
| `managed/ltm.rs`, `managed/monitors.rs`, `objects.rs`, the projections in `archive.rs` | Removed. Generated typed objects replace the readers. `bigip-conf` renders text. |
| `managed/connections.rs` | `adaptor`, as a facet that uses `profiler` |
| `bigip-model/ltm.rs` | The LTM pack in the catalogue |
| `bigip-model/rest.rs` | `adaptor`, as the REST source |
| `bigip-model/order.rs` | The order from links goes to `bigip-object`. The device rules go to `planner`. |
| `bigip-model/lifecycle*` | `planner`. The kind list in it is generated from the catalogue. |
| `bigip-model/observe.rs` | `adaptor` |
| `bigip-model/secret*` | The secret value type goes to `bigip-object`. Which fields are secret, and their names, go to the catalogue. The rest goes to `secrets`. |
| `bigip-estate/address.rs` | Removed. The estate uses the address and endpoint values of `bigip-object`. |
| `bigip-orchestrator/application*` | `application` for the document, `orchestrator` for the rollout |
| The journal interface, transaction and fixture backend in `bigip-orchestrator` | `execution` |

`bigip-model` and `bigip-device` then have no contents and go away.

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

**From an archive.** An archive has the certificate files, so the archive driver fills the same fields that REST and tmsh give. This is a codec of the archive driver, not an analysis, and it needs no package of its own.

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

`bigip-object` and `bigip-catalogue` use only the Rust standard library, and `bigip-conf-tree` and `bigip-conf` read no network. The code that moves to them must keep these rules.

### Bindings

Each language package has the same layers, with the names of that language. Generated model classes are in the model layer.

| Language | Example |
|---|---|
| Python | `bigip_control.transport.ssh`, `.driver.tmsh`, `.adaptor`, `.model.ltm`, `.planner`, `.estate`, `.orchestrator` |
| Go | One package for each layer: `bigip/transport/ssh`, `bigip/driver/tmsh`, `bigip/adaptor`, `bigip/model`. The model is one package, because kinds link to each other in cycles. |
| Java | `com.bitwisecook.bigip.adaptor` and so on |
| TypeScript | Subpath exports: `bigip-control/adaptor`, `bigip-control/model/ltm` |
| Tcl, Ruby | Namespaces `::bigip::adaptor`, `Bigip::Adaptor` |
| C, C++ | One header for each layer, and one generated header for each module of the model |

The protocol names each request with its layer, as in `adaptor.load` or `driver.tmsh.query`. A request to a driver names its transport, as in `{"transport": "shell-rest"}`. Tests, examples and manual pages are in the folder of their layer. A [driver that the user writes](#sources) is a class, function or procedure in the driver layer of the binding, which Rust calls in the same process.

### How the layers stay separate

- A CI check compares the dependencies of each package with the figure. It fails on an arrow that points up or sideways.
- A public signature names only types of its own layer or of a lower layer.
- Drivers do not depend on `bigip-object`. They return native replies.
- A driver depends on `bigip-transport`, not on a transport package. A test gives each driver a fixture transport.
- Above the adaptor, only the interfaces of the adaptor give access to a device.

### Portability

| Builds for WebAssembly | Needs a network or a process |
|---|---|
| `bigip-object`, the catalogue, `bigip-archive`, the archive and tmstat drivers with the file transport for bytes in memory, the adaptor with only the archive source, the planner, applications and the estate | The HTTPS, SSH and shell over REST transports, the REST, tmctl and Declarative API drivers, the journal |

## The catalogue

One catalogue holds every fact that more than one layer uses. The model, each driver, the adaptor and each binding read it. Today these facts are in separate files and in code: the REST routes and fields, the tmsh topics, the LTM schema in Rust, the list of approved writes, the kind lists and the coverage of the bindings. Most facts apply to more than one driver. For example, the members of a pool are a block in tmsh and in an archive, a subcollection in REST, and a list of addresses with one port in a declaration. They are one field of the model, so one entry must describe all three forms.

Every entry has one [ID](shared-catalogue.md#sources), such as `ltm/virtual#default-pool`. Each part adds facts to the same IDs. No part copies a fact from a different part.

| Part | Facts | Who reads them |
|---|---|---|
| Model | Kinds, families, aliases, fields, shapes, value types, units, keywords, enumerations, defaults, links and their settings, parts, unique fields | `bigip-object`, the text reader, `bigip-conf`, the planner |
| tmsh | The component path of each kind, the native name and syntax of each field, list operators, the commands and their arguments, and the effect of each verb | The tmsh driver over each transport, the archive driver, `bigip-conf` |
| REST | Routes and methods, the collection of each kind, the `tm:` kind string, the REST name and JSON form of each field, query options, `selfLink` rules, tasks and transactions | The REST driver, the shell over REST transport |
| Declarative API | Classes, their properties, and the kinds and fields that each class makes | The Declarative API driver |
| tmstat | Tables, columns, sizes, types and merge rules. The key columns of each table and the kind and fields that they identify. The statistic that each column gives, with its unit. | The tmctl and tmstat drivers |
| Adaptor | The operations: inputs, results, errors and effects. Facets and their sources. The equivalence of a field across drivers, with the known differences. | The adaptor, `qualify`, `describe` |
| Capabilities | Evidence for each operation, kind or family, driver, schema range and build range | `qualify`, `describe`, the manuals |
| Bindings | The name of each item in each language, its native type, its member page, examples, scenarios and fixture tests | The binding generators, the manuals, the coverage check |

- **One map from native to model.** The tmsh, REST and Declarative API parts each map a native name to a field ID. Each codec is generated from its map. A codec written by hand is necessary only for a difference that the map cannot express, and the catalogue records that difference.
- **tmsh text is one syntax.** SSH, shell over REST and the text in an archive use the tmsh part. Thus the archive and tmsh drivers cannot disagree about a field.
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
| tmstat | Each segment describes its own tables and columns. Read that description from every segment of a lab device with a known provisioning profile. A table can be present only when its module is provisioned, so the union of more than one profile is necessary. To join tables to kinds, make a fixed set of objects in a test partition, and record which rows have their keys. |

The results of these methods are private, as the [licence rule](shared-catalogue.md#licences-of-the-sources) says. They are evidence for the reviewed packs, not a part of the public catalogue.

### Where the parts live

The format, the compiler and the model part are in `bigip-catalogue` in bigip-conf-tree-rs, because `bigip-object` and `bigip-conf` read them. The tmsh part is also there, because the text reader and `bigip-conf` use it. The REST, Declarative API, adaptor, capability and binding parts are in `catalogue/` in this repository. They extend the IDs of the model part, and the same compiler builds them. A part never changes a fact from a part below it.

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
    Path(ObjectPath), Secret(SecretRef),
    Serial(Box<[u8]>), Digest(Digest), DistinguishedName(DistinguishedName),
}
```

- `OpenEnum` keeps a word that the pack does not know.
- A numeric field that also accepts a word holds `Keyword` for the word.
- `Decimal` is an exact scaled number, as [interchange](api/README.md#interchange-and-versions) requires.
- `Serial`, `Digest` and `DistinguishedName` hold the facts of [certificates](#certificates-and-keys) in one form, whatever form the source wrote.

### State and origin

A field is not only a value. Each field has a state, as the [adaptor](api/adapter.md#one-meaning-for-each-field) specifies.

```rust
pub enum FieldState {
    Known { value: Value, origin: Origin },
    ExplicitNull,
    Unset,                          // proof that the source omitted it
    Unread(UnreadReason),           // the source did not give it
    Opaque(Raw),                    // a value that the pack does not understand, kept as it was
}
pub enum Origin { Explicit, Default { version: Version }, Inherited(ObjectRef), Calculated }
```

- The text reader stops writing defaults in as words. A default is `Known` with `Origin::Default`.
- An empty member list is `Known(Map(empty))`. An omitted list is `Unset`. An unread page is `Unread`.
- A field that the catalogue does not describe is `Opaque`, under its native name. A program can read it. The model searches only `Opaque` and `Code` values for names, and marks those links `Via::Text`.

### Links

A link can be at any depth in a value, and it can have settings.

```rust
pub struct Link {
    pub path: FieldPath,            // ["profiles", "/Common/http"], ["actions", 0, "pool"]
    pub target: Target<NodeId>,
    pub settings: Option<Fields>,   // context, ratio, order
    pub via: Via,                   // Field, Code { command }, Text
}
```

- `Object::link("default-pool")` keeps its meaning. A dotted path or a `FieldPath` reaches a link in a record or map.
- `Via::Code` carries the iRules command that names the object, from the iRules analyser. The model stops searching code word by word.
- A family target, such as `ltm profile *`, resolves to the actual kind.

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
| `object.follow("default-pool.members.node")` | Each target, or the `LinkError` of each step |
| `object.links()`, `object.links_at(path)` | Every link with its path, settings, state and source |
| `object.used_by()`, `object.used_by_field(field)` | Reverse links from the index |
| `object.walk(direction, filter, limit)` | Each reachable object one time, with the path to it. The visited set and the limit are part of the walk. |
| `Collection` | One type for every list, map, set of parts and query result. It keeps the order, and it gives an item by key or by position. |

The model gives these queries only. The query language in f5q-rs uses them.

Several configuration files of one device make one view. Several devices make a set of views, one for each authority. A link never crosses an authority. The estate joins views by native key.

### Coverage and facets

```rust
pub struct Coverage {
    pub read: BTreeMap<Kind, Scope>,        // what was read in full, for each kind
    pub visible: Scope,                     // the partitions that the account can see
    pub facets: BTreeSet<Facet>,
}
pub enum Scope { All, Partitions(BTreeSet<Box<str>>), None }
pub enum Facet { Running, Persisted, State, Statistics }
```

- *Not found* needs `read` and `visible` to cover the scope of the name.
- The adaptor finds `visible` from the role of the account, or from the source. A UCS archive is `All`. The caller can no longer say `whole` without evidence.
- State and statistics are facets of the same object, such as `member.facet(Facet::State)`. They use the same values as configuration. Each facet has its own revision.

### Drafts

A draft records its baseline, the paths that you changed and the clears that you asked for, as the [adaptor](api/adapter.md#one-pool-without-an-estate) specifies. An edit can be at any path in a value.

| Edit | Effect |
|---|---|
| `set(object, path, value)` | Sets a scalar, a field of a record or the alternative of a choice |
| `clear(object, path)` | Returns the field to its default. This is not the same as an empty value. |
| `insert(object, path, key, value)`, `remove(object, path, key)` | Adds or removes one entry of a map, and leaves the other entries |
| `move_entry(object, path, from, to)` | Changes the position of an entry in a list or a positional map |
| `link(object, path, targets, settings)` | Points a field at objects, with the settings of each link |
| `set_settings(object, path, settings)` | Changes the settings of one link, and neither end |
| `rename`, `move_folder`, `delete`, `add`, `add_part`, `reviewed` | As now |

- The catalogue tells which kinds and fields a draft can change. An observe-only kind, an `Opaque` field and an `Unread` field refuse an edit.
- An edit keeps the `FieldState` before it. Thus `prepare` shows the value before, and refuses an edit that starts from an unread value.
- An edit uses the catalogue name of the field. A binding changes only the case.
- In the protocol, a draft finds an object by an index from position to object, not by a scan.

## The adaptor

### Sources

One interface reads native data for the adaptor. The code that joins one driver to this interface is the **codec** of that driver, as `ResourceCodec` in the [adaptor](api/adapter.md#how-to-bind-a-driver). Each codec is in the adaptor package, beside the interface. On this page, a *binding* is always a language package.

```rust
pub trait Source: Send + Sync {
    fn identity(&self, call: &Call) -> Io<'_, DeviceIdentity>;
    fn read(&self, call: &Call, plan: &ReadPlan) -> Io<'_, Batch>;
}

pub struct ReadPlan { pub kinds: BTreeSet<Kind>, pub names: Vec<ObjectRef>, pub facets: BTreeSet<Facet> }
pub struct Batch { pub inputs: Vec<Input>, pub coverage: Coverage, pub provenance: Provenance }
```

| Source | Uses | How it reads a kind |
|---|---|---|
| REST | `bigip-driver-rest` | One pager for every collection, with the subcollections expanded. Statistics for the statistics facet. |
| tmsh | `bigip-driver-tmsh` over the SSH or the shell over REST transport | `list` for configuration and `show` for state. The text reader reads the stanzas. |
| Archive | `bigip-driver-archive` over a file, SFTP or a REST download, and the text reader | Each file with its scope and positions |
| Declarative API | `bigip-driver-declared` | Declared resources, as objects of their kinds |
| tmctl | `bigip-driver-tmctl` over SSH or shell over REST | Statistics only. Rows of the tables that the catalogue joins to the kind. |
| tmstat | `bigip-driver-tmstat` over a file, SFTP or an archive | Statistics only, from segment files, with the merge rule of each column |
| A user driver | The driver layer of a binding | It gives `Input` records |

The [equivalence cases](api/adapter.md#equivalence-cases) are one test suite. Each source must pass it for each fixture.

### Load

- `load` reads each target kind of a `follow` path, not only the first.
- It reads two times and compares revisions, as now, for every source that has revisions.
- `observe` is a `load` of one key with a projection. It gives the `Observation` that the planner uses, so the planner keeps its interface.
- `extend` reads only the kinds that are missing.
- `prepare` calls the planner. `qualify` calls the driver.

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
| iControl REST | Create, modify, replace or delete of one object | A REST transaction | `If-Match` with the ETag, or a check of the generation |
| tmsh | One tmsh command | A `cli transaction`, or `load sys config merge` | A check of the revision before the change |
| Declarative API | The declaration of one application | One declaration | The version of the declaration |
| Archive | None. An archive is read-only. | | |

- A codec can make the footprint wider than the step, for example a write of the whole pool. The preview shows the actual footprint, as the [canonical change example](api/adapter.md#canonical-change-example) says.
- `qualify` refuses a write until a capability record exists for the operation, the kind, the driver and the build. The list of approved writes in `appliance.rs` becomes such records.
- Apply, save and activate are three separate operations. `save sys config` and policy apply are never a side effect of another operation.
- A write that was possibly delivered is never sent again on a different transport.
- A secret field accepts only a secret reference. The worker resolves it and the driver writes it. No other layer holds the value.
- The typed writes now in the code stay as they are during the move. These are `ensure_rule_source`, `ensure_attachments`, `edit_attachments`, `Writer::run`, `merge`, `edit` and `apply_declared`. Then each one becomes a driver operation or a step of this path.

### Operations that are not objects

Each operation of a driver has one place in the adaptor, or stays an operation of the driver only.

| Driver operation | In the adaptor |
|---|---|
| Statistics, tmsh `show`, the state of members and nodes | Facets of objects. See [statistics through tmsh](#through-tmsh). |
| Identity, version, build and provisioned modules | `describe`, and the provenance of each view |
| iRule timing, profile timing and the connection table | Samples, through the profiler. A sample links to the rule, the virtual server and the members in a view. |
| Certificates, SSL profiles and cipher groups | Objects of their kinds. The TLS findings of the adaptor read the view. |
| UCS save, collection and download, backup, SCF fetch | Snapshot operations. Each returns a new archive source. |
| File upload and download | Driver operations. The adaptor uses them for snapshots and policy documents. |
| REST tasks and transactions | Parts of the REST codec of the executor. A program can also use them through the driver. |
| tmsh verbs, such as install, load, save, reset-stats and reboot | Typed commands. The catalogue lists each command and its effect, so `qualify` can control it. |
| Logs | A read with a time range, outside the graph |
| Endpoint inspection and raw REST requests | The REST driver only. The REST part of the catalogue describes each route. |
| Declarative applications | Each declared application is an object, and links to the objects of the kinds that it declares |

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

- its sort: `Counter`, which only increases until a reset; `Gauge`, a current value; `Maximum`; `Text`; or `Key`
- its unit, and the unit and scale of each driver form
- the name in each driver, and the table and column for tmctl and tmstat
- the merge rule for more than one segment, such as a sum for a counter

**Identity of a row.** A tmctl or tmstat row does not use the name of the object. For example, a pool member row has the pool, the address and the port, and the configuration names the member by its node. The tmstat part of the catalogue tells which key columns identify which kind and which fields. The adaptor joins the row to the object through the view, for example from the address to the node and then to the member. A row that agrees with no object, or with more than one, is reported with its keys, and is never joined by a guess.

**Samples.**

```rust
pub struct Sample {
    pub object: ObjectRef,
    pub time: SystemTime,            // the time that the device gave, not the time of the read
    pub epoch: Epoch,                // changes when the counters restart, such as a TMM restart
    pub source: SourceId,
    pub values: BTreeMap<StatId, Value>,
}
```

- A rate needs two samples of a counter with the same epoch. A lower value or a new epoch is a reset, and gives no rate.
- The tmstat driver merges the segments of all TMMs with the merge rule of each column, as tmctl does. The equivalence cases prove that tmctl and tmstat give the same sample.
- A segment changes while the driver reads it. The driver reads the label of the segment before and after, and reads again if the label changed.
- Each value keeps its source and its time, so a view can hold configuration from REST and statistics from tmctl together.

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
- **Facts route to drivers.** The capability part of the catalogue tells, for each field, statistic and operation, which drivers can give or do it on which builds and with which account. For a read, the adaptor makes one plan, sends one batch to each driver that it needs, and joins the results. The [profile](#capabilities) gives the order when more than one driver can give a fact.
- **Values keep their origin.** Each value records its source, its time and its revision. If two drivers give different values for one field, the view keeps both and reports the difference. It does not choose one in silence.
- **Revisions.** Drivers can read at different times. The adaptor records the revision of each batch. If the revision changed between batches, the adaptor reads again, or marks the view as made from more than one revision.
- **Writes.** The planner gives semantic operations. For each operation, the adaptor selects a codec from the capability records, for example tmsh for a kind that only tmsh can make. A draft that needs more than one driver is split into groups. Each group is atomic in its own driver. The groups are in the order of the links. The preview shows each group and says that the whole change is not atomic. The adaptor reads back after each group.

### Errors, calls and sessions

- Each layer has its own error type, and each type converts to the `Problem` of the [public API](api/README.md#common-records). A `Problem` has a stable code, a class, the certainty of delivery and the source path.
- The transport sets the delivery: `NotSent`, `MaybeDelivered` or `Answered`. No layer above it changes the delivery.
- The driver adds the native class, such as `NotFound` or `Denied`, and the first status of the API.
- The adaptor adds the key, the field path and the operation.
- No layer reads the text of an error to make a decision.
- A `Call` goes down through every layer with its deadline, its cancellation and its limits. A transport applies the remaining budget to each exchange.
- A transport owns its connections and their pool. The REST driver owns the login, the refresh and the revocation. The shell over REST transport and the Declarative API driver use that REST session, so an appliance has one login for each account.
- An `Appliance` closes the sessions that it opened. A session from the caller stays open.

### Capabilities

- The codec of each source registers what it can do: the operation, the kind or family, the facet, the schema range, the build range and the evidence.
- `describe` gives the coverage of a kind for each operation: observable, understood and manageable, as the [shared catalogue](shared-catalogue.md#coverage-by-operation) specifies.
- If an appliance has more than one source, its profile gives the order. The adaptor uses the next source only after a failure with `NotSent`. Each observation keeps its own source.
- SSH and shell over REST are two transports of the tmsh and tmctl drivers. They must pass the same tests.

### What goes away

`lifecycle::Kind`, `ObjectKind`, `LtmReader` and its readback types, the archive projections, `object_to_scf_stanza` and the Python `Graph` all go away. Typed classes for each kind are generated from the catalogue, in Rust and in each binding, as the [shared catalogue](shared-catalogue.md#what-is-generated) specifies. `ObjectId` holds an `ObjectRef` and an authority.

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
| Bindings | The same request gives the same result in every language | `bindings/tests` and the shared expected results |
| Live | Reads, and the qualified writes, on lab devices | Results stay in a private location |
| Layers | The CI check of dependencies | The figure on this page |

## Order of the work

Each step ends with a test that proves it. Push in the order bigip-archive-rs, bigip-conf-tree-rs, bigip-conf-rs, bigip-control-rs, f5q-rs, because each pins the one before.

| Step | Repositories | Done when |
|---|---|---|
| 1. Layout | bigip-control-rs | The packages and the binding folders have the layer names. Each driver takes its transport through an interface in `bigip-transport`, and shell over REST is a transport package. The CI check of dependencies passes. No behaviour changes. |
| 2. Archive | bigip-archive-rs, bigip-control-rs | One function in `bigip-archive` opens every format. The archive driver is a thin package over it, with one transport interface. Each file keeps its scope. |
| 3. Values, state and links | bigip-conf-tree-rs, bigip-control-rs | The five current kinds use the new values. The estate uses the address and endpoint values of `bigip-object`. The tmsh quotes have one implementation. The equivalence cases pass for archives and REST. |
| 4. Catalogue | bigip-conf-tree-rs, bigip-control-rs | The compiler builds every part into one file. The current catalogue files, the LTM schema and the list of approved writes are in it. `load` accepts every catalogued kind, and a generic object shows its fields. The codecs for the five current kinds come from the maps. |
| 5. tmsh | bigip-control-rs | SSH and shell over REST make the same view as REST and archives, for every fixture. |
| 6. Queries and order | bigip-conf-tree-rs, bigip-conf-rs | The indexes and the operations above. The order from links is in `bigip-object`, and `bigip-conf` and the planner use it. The text reader has a public interface for tmsh output. The older graph goes when bigip-conf no longer uses it. |
| 7. One model | bigip-control-rs | The parallel readers and kind lists are gone, and so is the TLS text reader. `object_to_scf_stanza` is gone. The TLS findings read views, and an archive gives the same certificate fields as REST. The planner reads through the adaptor. |
| 8. Writes | bigip-control-rs | The planner gives semantic operations, and the REST, tmsh and Declarative API codecs encode them. Capability records replace the list of approved writes. The typed writes go through this path. |
| 9. Bindings | bigip-control-rs | Generated classes in every language. The protocol carries the catalogue digest and full values. Go uses the native library when it is loaded. |
| 10. f5q-rs | f5q-rs | f5q-rs reads views from the adaptor. Its tests pass on archives, REST and tmsh. |
| 11. Statistics | bigip-control-rs | The tmctl and tmstat drivers, and the tmstat part of the catalogue. Samples from REST, tmsh, tmctl and tmstat join to the same objects, and the equivalence cases pass for each. The typed readers for timing and connections read samples. |
| 12. Across drivers | bigip-control-rs | Reads join facts from more than one driver. A draft that needs tmsh and REST runs as ordered groups, with a readback after each. |

Step 1 moves code only, so it can start now. Steps 2, 3 and 4 can run in parallel.

## Decisions that are open

| Question | Options | Proposal |
|---|---|---|
| Where the parts of the catalogue live | All in bigip-conf-tree-rs, all in this repository, or split by who reads them | Split: format, compiler, model and tmsh parts in bigip-conf-tree-rs; the other parts here. See [the catalogue](#where-the-parts-live). |
| How much of each codec is generated | All of it, or the maps only with code for each difference | The maps, with a catalogue entry for each difference that needs code |
| Facts for the public packs | Public F5 tables and reviewed packs only, or also data from the iRules registry under a licence that permits it | Public tables and reviews. Data from the registry would need a licence change from its contributors. |
| `Raw::Json` in `bigip-object` | A `serde_json` feature, or conversion to `Block` in the REST source | Conversion in the source, so the model stays on the standard library |
| Sync or async `Source` | The `Io` future of the [public API](api/README.md#signature-conventions), or the blocking calls of the drivers now | The `Io` future, with a blocking facade |
| A package for each layer | As shown, or modules in fewer packages | A package for each layer |
| Spelling | `adaptor` or `adapter` | `adaptor` in prose, packages and bindings. The design pages use both now. |
