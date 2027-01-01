# BigIP::Adaptor

[Ruby manual](index.md#api-reference)
· [BigIP::Adaptor](../../../ruby-api/BigIP/Adaptor.html)
· [The adaptor layer](../../../docs/design/layers.md#the-adaptor)

Use an adaptor to load device observations, draft checked changes and
recover admitted runs. Give it a driver for each authority and providers
for the journal, credentials or secret resolution where required.
`Adaptor.open` needs the native module of the gem. A wait takes `timeout:`
in seconds. `nil` gives no caller wait limit.

<a id="ruby-adaptor-layers"></a>

<!-- diagram: linked control-layers -->

![The Ruby adaptor uses a driver and transport for device requests, and a journal for admitted runs.](../../../docs/guides/control-layers.svg)

## Waits

- Each call that does I/O waits on a call of the library. `timeout:` is the
  limit of that call.
- A wait releases the GVL, so other Ruby threads run.
- `Thread#raise`, `Thread#kill`, `Timeout.timeout` and Ctrl-C end a wait
  promptly, with their own exception. A trap that raises nothing ends the
  wait with `CancelledError`.
- The limit or an interrupt ends the wait, never the run. After the admission,
  `tx.run` gives the run, and `run.outcome` waits again.
- Exchanges, secret resolvers and credentials functions run in Ruby threads with the name
  `bigip-callbacks`, never in the thread that waits. Each call has its own thread, so they must be safe in threads.
  The end of a wait does not stop such a call. A `StandardError` of an
  exchange is the `cause` of the error of the wait. Another exception, or a `throw`, goes on in the thread that waits.
  With waits in more than one thread on one adaptor, the binding cannot find the
  wait of an exception, and the error has no `cause`.

## Adaptor

| Call | Result |
|---|---|
| `BigIP::Adaptor.open(drivers, providers: nil)` | An `Adaptor` with one driver per authority. Legacy arrays use the ordered list rule. |
| `adaptor.device(authority)` | A `Device`. No I/O. |
| `adaptor.estate` | A `ConnectedEstate` for the adaptor's registered authorities. No I/O. |
| `adaptor.run(id)` | The `Run` of an ID, from the journal |
| `adaptor.recover` | An `Array` of `RunStatus`, for each run that the call continued |

## Find workload associations

Use [`adaptor.estate.workload_associations`](../../../ruby-api/BigIP/ConnectedEstate.html#method-i-workload_associations)
to resolve a workload to device objects or to look up a device object by its
authority and typed key. Your resolver supplies each source's observed revision,
matches and coverage. A part key includes the key of its parent.

```ruby
types = BigIP::WorkloadAssociations
# Your register says that this workload uses this pool.
workload = types::WorkloadId.new(provider: "registry", name: "checkout")
pool = adaptor.device("east").key("ltm/pool", "/Tenant/checkout")
object = types::ObjectId.new(authority: "east", key: pool)
match = types::Match.new(workload: workload, object: object)
source = types::Source.new(source: "registry", revision: "r7", matches: [match])

# Ask for the objects of the workload. The library calls your block, and does not read the device.
report = adaptor.estate.workload_associations(workload, timeout: 1) do |_selected|
  [source]
end
puts report.sources.first.matches.first.object.key.name
```

For the reverse lookup, pass `object` and return only matches for that object.
Use `partial_reason:` for an incomplete source and `ambiguity:` for a candidate
relationship. Return an empty array when you have no source coverage. The SDK
validates the scopes and freezes the report. Association evidence grants no
write authority. The block runs on the calling Ruby thread. Bound its I/O
there. The SDK checks its own deadline before the block and rejects late
results. A resolver's `StandardError` is available as the SDK error's cause.

## Connections and drivers

A `Connection` is the transport to one authority. It holds no password: at each
login, a driver asks the credentials function of the `Providers`. Each
connection and each driver is frozen.

The certificate of a device must come from a public certificate authority. The
`ca_file:` or `ca_pem:` of `Connection.https` gives your own authorities, such
as that of your company, as a PEM file or PEM text. Then only those are
trusted. The first call fails with the code `bigip.transport.certificate` if
the certificate is not from them, or does not have the name or the address that
you connect to in its subject alternative name. The certificate that a new
BIG-IP makes for itself normally does not have it, so give the device its own
certificate first.

| Call | Result |
|---|---|
| `BigIP::Connection.https(authority, account, verify_tls: true, ca_file: nil, ca_pem: nil)` | HTTPS to a management authority, such as `bigip.example:443` |
| `BigIP::Connection.ssh(authority, account, known_hosts)` | SSH, with an OpenSSH known-hosts file |
| `BigIP::Connection.shell_over_rest(https)` | The device shell and tmsh through iControl REST of an HTTPS connection |
| `BigIP::Connection.asm_shell(shell)` | The `/mgmt/tm/asm` routes through the device shell, for `asm:` of `TmshDriver` |
| `BigIP::Connection.file(path)`, `BigIP::Connection.bytes(name, content)` | A UCS, SCF or QKView, from a file or from its bytes |
| `BigIP::Connection.fixture(device)` | The `FixtureDevice` in memory, for tests: iControl REST and tmsh |
| `BigIP::Connection.exchange(mine = nil, verifies_tls: nil) { \|request\| ... }` | iControl REST through your exchange: an `Exchange`, an object with `call`, or the block |
| `connection.with_account(account)` | A copy for another account |
| `BigIP::RestDriver.new(connection, tmui: nil)` | The iControl REST driver, for reads and writes |
| `BigIP::TmshDriver.new(connection, tmui: nil, asm: nil, shell: nil)` | The tmsh driver, for reads and writes. `shell:` is for ZoneRunner. |
| `BigIP::TmctlDriver.new(shell)` | Reads statistics over a shell. Pair it with a REST or tmsh configuration driver. |
| `BigIP::ArchiveDriver.new(connection, format: nil, passphrase: nil)` | The archive driver. Read-only. `format:` is `:scf`, `:ucs` or `:qkview`, and without one the driver infers it. `passphrase:` is the `SecretToken` of an encrypted UCS. |
| `BigIP::TmuiDriver.new(connection)` | The tmui driver over HTTPS. Only for `tmui:` of a REST or tmsh driver. |

## Providers

| Call | Result |
|---|---|
| `BigIP::Providers.in_memory(secrets: nil, credentials: nil) { \|lookup\| ... }` | A journal that ends with the process |
| `BigIP::Providers.journal(directory, secrets: nil, credentials: nil) { \|lookup\| ... }` | A durable journal |
| `providers.with_secrets(resolver)` | The same providers with this resolver |
| `providers.with_credentials(function) { \|authority, account\| ... }` | The same providers with this credentials function |

An exchange gets a `RestRequest` and returns `[status, headers, body]`. A resolver
has `resolve` or `call`. It gets a `SecretLookup` and returns a `String`, a
`SecretValue` or `nil`. A credentials function has `call`. It gets the authority
and the account, and returns the password as a `String` or a `SecretValue`, or
`nil`. `nil` or an exception fails the login with `UnauthenticatedError`, code
`bigip.credentials.failed`.

## Compose drivers and choose read freshness

Use [`BigIP::ListDriver`](../../../ruby-api/BigIP/ListDriver.html) with
`rule: :ordered` when one authority uses more than one driver. Later drivers
can supply fields missing from the first answer. A failed primary read
permits fallback only when the request did not send. A checked change uses
one driver if it can carry the full change. If the preview proposes ordered
groups, review `preview.groups` and use `tx.accept_ordered` before committing.

Use [`BigIP::CachedDriver`](../../../ruby-api/BigIP/CachedDriver.html) for queries
that can accept older configuration observations.
[`device.load_kept`](../../../ruby-api/BigIP/Device.html#method-i-load_kept)
uses the shorter of the driver and call age limits, in seconds.
`device.load` reads fresh. Qualification, readback and recovery use fresh
evidence. The cache can still give an older answer after an outside writer
changes the device.

`device.names("ltm/pool")` reads the key of each pool without its settings.
`device.names_kept` also permits a kept answer. `view.read_at` is the time of
the oldest answer in a view. `device.caches` gives a `BigIP::CacheStatus` for
each cache. Call `device.clear_caches` after a change by another program.

If an authority has two drivers of one type, give one of them another `name:`.
A view gives the name as the source, and errors and the journal have it.
A recovery needs the name that the run had.

Run this example with the gem installed. It prints `present` twice, from a
fresh read and then a read that permits a kept answer. It uses an in-memory
fixture and sends no writes.

```ruby
require "bigip"

# Make a pool with one member. The device is only in memory.
fixture = BigIP::FixtureDevice.with_pool("/P/web", [["/P/node:80", 2]])
rest = BigIP::RestDriver.new(BigIP::Connection.fixture(fixture))
# Put a list of drivers behind a cache. The cache keeps an object for 60 seconds.
drivers = BigIP::ListDriver.new([rest], rule: :ordered)
cached = BigIP::CachedDriver.new(drivers, max_age: 60)
device = BigIP::Adaptor.open({ "east" => cached }).device("east")
key = device.key("ltm/pool", "/P/web")
# `load` always reads from the device.
puts device.load(key).observation(key).presence
# `load_kept` can give the object from the cache, if it is less than 10 seconds old.
puts device.load_kept(key, max_age: 10).observation(key).presence
```

[Driver routing](../../../docs/design/layers.md#connections-and-drivers) ·
[Observation glossary](../../../python-api/glossary.html#term-Observation)

## Device and View

`device.load` reads the requested objects. With the archive driver it
reads saved bytes. The view and its typed getters use the resulting
[observations](../../../docs/glossary.rst#term-Observation) without refreshing
the source. Request a new view to get newer evidence. Inspect
`view.refused` after a partial load.

[Device#load](../../../ruby-api/BigIP/Device.html#method-i-load)
· [View#observation](../../../ruby-api/BigIP/View.html#method-i-observation)
· [Read and interpret a saved topology](archive-observation.md)

<a id="read-one-ruby-observation"></a>

<!-- example-links: dynamic-ruby-observation -->

```ruby
require "bigip"

connection = BigIP::Connection.file("fixtures/archive-objects.scf")
adaptor = BigIP::Adaptor.open({ "snapshot" => BigIP::ArchiveDriver.new(connection, format: :scf) })
device = adaptor.device("snapshot")
key = device.key("ltm/virtual", "/Tenant/App/checkout")
view = device.load(key)
observation = view.observation(key)
puts observation.presence
```

With the [complete archive fixture](archive-observation.md#run-the-complete-example),
the excerpt prints `present`. That is evidence about the named object in
the saved configuration.

| Call | Result |
|---|---|
| `device.authority` | The authority |
| `device.key(kind, path)`, `Ltm::Pool.ref(path)` | A `Key`. No I/O. Two keys with the same kind, name and parent are equal. |
| `key.part(kind, name)`, `key.parent` | The `Key` of a part, such as `pool.part("ltm/pool/members", "/Common/web1:80")`, for `tx.add` and `tx.delete`. The `Key` of its object |
| `device.load(*targets, follow: [], whole: false, partial: false, timeout: nil)` | A `View`. A target is a class or a kind for every object of it, or a `Key` or an object. `follow` has link paths, such as `"default_pool.monitor"`. With `partial`, `view.refused` has each kind that the device refused. |
| `device.identity`, `device.access` | A `DeviceIdentity` with `version` and `build`. An `AccountAccess` with `account`, `shell`, `roles` and `sees_all_partitions?`, or `nil` for an archive |
| `device.statistics(view, kind, timeout: nil)` | A `Hash` with `authority`, `samples`, `unjoined` rows and `refused` fields. Requires a `View` from a load of that device. |
| `device.transaction(request_id: nil, owner: nil)` | A `Transaction`. No I/O. With an owner, a claim of another owner is the blocker `bigip.ownership.other`. With no owner, only unclaimed objects change. |
| `device.restore(stored)` | A `Transaction` from `tx.stored`, as a `Hash` or JSON text |
| `device.adopt(keys, owner:, actor:, approval:, managed: [], expected: nil, timeout: nil)` | A `Claim` for each key, in the journal. No write to the device. With `expected`, a change since that `View` raises `StaleError` with `bigip.adopt.changed`. |
| `device.claims(keys)` | The `Claim` of each key, or `nil`. Reads the journal only. |
| `device.relinquish(keys, owner:, actor:, approval:)` | Ends the claims, and gives them. No claim raises `NotFoundError` with `bigip.ownership.none`. |
| `claim.key`, `.owner`, `.managed`, `.revision`, `.digest`, `.actor`, `.approval`, `.at` | `managed` is empty for the full object. `revision` can be `nil`. |
| `view.all(Ltm::Pool)` | A frozen `Hash` from each full name to its object. An empty result describes the loaded kind in the available scope. |
| `view[Ltm::Pool, name]`, `view[key]` | The object, or `nil` if the device does not have it. `NotLoadedError` if the view cannot tell |
| `view.fetch(Ltm::Pool, name)`, `view.fetch(key)` | The object, or `NotFoundError`, or the value of the block |
| `view.each`, `view.size` | `View` is `Enumerable` over its objects |
| `view.observation(key)`, `view.observations` | The `Observation` of a key or an object, or `nil`. All of them, in key order |
| `view.refused` | A `Hash` from each kind that the device refused to its error |
| `observation.key`, `.source`, `.presence`, `.revision` | `presence` is `:present`, `:absent` or `:unknown` |
| `observation.fields`, `observation.field(name)` | A frozen `Hash` of `Field`, or one `Field` |
| `observation.parts` | A frozen `Hash` from each part name to its `Observation` |
| `observation.sources`, `observation.source_of(name)` | Each field that another driver gave, to that driver. `source_of` gives `source` for each other field. |
| `observation.differences` | A frozen `Hash` from each field that another driver gives with a different value to `[driver, Field]` pairs |
| `view.differences` | Each `SourceDifference`, with `key`, `field`, `kept`, `source` (the driver of `kept`) and `others` (`[driver, Field]` pairs) |
| `field.name`, `.state`, `.value`, `.type` | `state` is `:known`, `:null`, `:unset`, `:unread` or `:opaque` |

### Review an onboarding deployment

These reads of Declarative Onboarding change nothing, and their results have no secret value.

| Call | Result |
| --- | --- |
| `device.onboarding_extension` | The version and the schema range. A device without the extension raises `BigIP::NotFoundError` |
| `device.onboarding_preview(document)` | The scope of a deployment. `possible_restores` is `nil` if the last declaration is not known |
| `device.onboarding_changes(document)` | `now` and `after` for each native field that the declaration sets |
| `device.onboarding_task(id)` | One observation of a task |
| `device.onboarding(reviewed, token, request_id:)` | A draft of the deployment. It makes no request |

```ruby
# Show each entry that the deployment removes, makes or changes outside the declaration.
device.onboarding_preview(document).side_effects.each { |effect| puts effect }
# Show what the declaration does to each native field.
device.onboarding_changes(document).fields.each { |change| puts "#{change.field}: #{change.effect}" }
```

### Read a statistics sample

A statistics sample includes the full object key, source, and values by statistic ID. Ruby keeps
large integer counters exact. Unknown `time_unix_ns` and `epoch` are `nil`. A known time is decimal
text containing the signed Unix nanoseconds.

## Transaction

| Call | Result |
|---|---|
| `tx.edit(pool) { \|edit\| ... }` | Changes an object with the methods of its class. Without a block, it gives the edit. |
| `tx.set(key, path, value)` | Sets a field. `nil` is not a value: use `clear`. |
| `tx.clear(key, path)` | Gives a field its default |
| `tx.pending(key, path, source)` | A value that another resource gives later |
| `tx.add(key) { \|edit\| ... }`, `tx.add(key, fields)` | Creates an object. A value can be a `BigIP::Pending`. |
| `tx.delete(key)` | Deletes an object |
| `tx.converge(key, desired, managed: nil)` | Each managed field gets its desired value. `nil` is a null. |
| `tx.secret(key, path, token)` | A secret field. It takes only a `SecretToken`. |
| `tx.stored` | The preview as a frozen `Hash` with no secret |
| `tx.load(timeout: nil)` | Reads the baseline |
| `tx.preview`, `tx.check` | A `Preview`, and an `Array` of errors. No I/O. |
| `tx.accept_irreversible` | Accepts the steps that have no inverse. Without it, a commit refuses them: `bigip.qualify.irreversible`. |
| `tx.accept_ordered` | Accepts the ordered groups of `preview.groups`. Without it, a commit refuses them: `bigip.plan.ordered`. |
| `tx.forbid_irreversible` | Refuses the steps that have no inverse, also after an accept: `bigip.call.irreversible` |
| `tx.activation(key, mode)` | `"copy"` or `"in-place"` for a WAF policy or an access profile that traffic uses. In place, the store and the apply run before the switch. |
| `tx.qualify(timeout: nil)` | Reads again and checks. Gives a `Preview`. |
| `tx.submit(timeout: nil)` | A `Run` |
| `tx.prepare(timeout: nil)` | A `Prepared`: it locks, runs each step before the switch, and stops before it |
| `tx.hold_limit = seconds` | How long a `Prepared` waits for the program before it aborts |
| `tx.commit(timeout: nil)` | An `Outcome` |
| `tx.run`, `tx.request_id` | The `Run` after the admission, or `nil` |

Each edit returns the transaction. A call that takes a `Key` also takes an object of a view.

## Typed classes for each kind

Each module of the catalogue, such as `ltm`, `net` or `sys`, has a module in
`BigIP::Model`. Ruby loads it at its first use. Each kind has a class, and each kind
that the library can manage also has an edit class. A link leads to the other object.

```ruby
require "bigip"

Ltm = BigIP::Model::Ltm

# Load every virtual server with its pool. This is the only step that reads.
view = device.load(Ltm::Virtual, follow: ["default_pool"])
pool = view.fetch(Ltm::Virtual, "/Common/checkout").default_pool

# A field gives a value of Ruby, or nil if it is not set on the device.
pool.members["/Common/web1:80"].ratio      # 2
pool.members["/Common/web1:80"].address    # a BigIP::Address

# Write the changes. Nothing goes to the device before the commit.
tx.edit(pool) do |edit|
  edit.members["web1:80"].ratio = 5
  edit.service_down_action = :reset
  edit.clear_description
end
```

| Field | Value |
|---|---|
| A number, a flag, a time | `Integer`, `true` or `false`, `Time` in UTC. A flag also has a method with `?`. |
| A word | A `Symbol`, such as `:reset`. A word that this version does not know is a `String`. `pool.word(:load_balancing_mode)` gives the word as BIG-IP writes it, and `Pool.words(:load_balancing_mode)` gives all of them by symbol. |
| An address, a network, an endpoint | `BigIP::Address`, `BigIP::Network`, `BigIP::Endpoint` |
| The destination of a monitor, such as `*:80` | `BigIP::ProbeTarget` |
| A link | The object. `nil` if the field is not set |
| A list of links | `BigIP::Model::Links`, which is `Enumerable`. `of(type)` gives the objects of one kind, and `names` gives the full names. |
| Parts, such as the members of a pool | A frozen `Hash` from each full name to its object |
| The monitors of a pool, a member or a node | `BigIP::Model::MonitorRule`, with `monitors`, `mode` and `minimum` |
| Each other field | A `String` |

- Each object has `ref` (its `Key`), `name`, `kind`, `parent`, `view`, `observation` and
  `field_state(name)`. `used_by` gives each object of the view that links to it. `complete?` of the
  result tells if the load read every kind that can have such a link.
- A field that the load did not read raises `NotLoadedError`, and a field that the source cannot
  give raises an error with its reason. Thus an absent value never looks empty.
- `object.links` has each link with its state, and raises no error: `name`, `reason`
  (`:not_configured`, `:not_found` or `:not_loaded`) and `object`.
- `certificate.matches?(key)` tells if a key belongs to a certificate. It raises an error if the
  source does not show one of the two public keys, for example for a key with a passphrase.
- A field has the name of the catalogue in snake case. A field with the name of a member, such as
  `name`, gets the suffix `_value`. A reserved word gets the suffix `_`, such as `end_`.
- An edit takes the same values, and refuses a wrong type, a word that the field does not have and
  an object of a wrong kind. It also takes a `BigIP::Pending` and a `BigIP::SecretToken`. An
  assignment of `nil` raises `ArgumentError`: call the `clear_` method to give a field its default.
- Each field is a real method, and each object is frozen. A misspelt field raises `NoMethodError`.
- `sig/bigip/model` has the RBS signatures. `bigip-control-generate ruby bindings/ruby` writes
  them.

## Preview, Run and Outcome

| Call | Result |
|---|---|
| `preview.ready?`, `.digest`, `.changes`, `.blockers`, `.blocker_codes`, `.to_h` | Each `Change` has `key`, `path`, `classification`, `before`, `operation` and `value` |
| `preview.irreversible` | Each step that has no inverse, an `IrreversibleStep` with `code`, `target` and `reason` |
| `preview.in_place` | Each owner that changes in place, before the switch, an `InPlaceOwner` with `target` and `reason` |
| `preview.warnings` | What the plan cannot check and the program should, a `PreviewWarning` with `code`, `target` and `reason`. It blocks nothing |
| `preview.groups` | Each group of an ordered plan, an `OrderedGroup` with `driver` and `keys`. Empty when one driver carries the change. |
| `run.id`, `run.status`, `run.stop` | `status` and `stop` give a `RunStatus` with `id`, `state`, `attempts` and `cause`. The cause is the error that says why the run did not commit or is in doubt, or nil |
| `run.outcome(timeout: nil)` | Continues the run until it has an `Outcome` |
| `prepared.run`, `prepared.preview` | The `Run`, and the qualified `Preview` that it prepared |
| `prepared.commit(timeout: nil)`, `prepared.stop` | Sends the switch and gives the `Outcome`, or aborts and gives the `RunStatus`. Each uses it up: a second one raises `ConflictError` with `bigip.prepare.done`. |
| `outcome.committed?`, `.attempt`, `.run` | `committed?` is false when the device already had the values |
| `outcome.accept_irreversible`, `.forbid_irreversible` | Accepts or refuses the steps of the revert that have no inverse |
| `outcome.accept_ordered` | Accepts a revert that runs as ordered groups |
| `outcome.revert(timeout: nil)` | Restores the values before the run, and gives its `Outcome` |

### Hold a prepared change

Use `tx.prepare` to admit the run and carry out its preparation steps.
Read `prepared.preview` for work that can take effect in place. Use
`prepared.commit` to send the switch or `prepared.stop` to abort before it.
If the commit wait times out, use `prepared.run.outcome` to wait on that
same run. See the [complete preparation fixture](../examples/adaptor/prepared_pool_edit.rb)
and the [shared admission diagram](checked-execution.md#checked-execution-diagram).
See [the native Prepared methods](../../../ruby-api/BigIP/Prepared.html).

### Read an outcome and revert

Use `outcome.committed?` to check whether the run committed and `outcome.run`
to inspect its journal record. `outcome.revert` requests a separate checked
inverse. Read the device again to confirm the restored value. The
[complete pool fixture](../examples/adaptor/checked_pool_edit.rb) reads the
ratio after both the original change and its inverse.
See [the native Outcome methods](../../../ruby-api/BigIP/Outcome.html).

## Errors

| Class | Extends | Class of the taxonomy |
|---|---|---|
| `InvalidError` | `ArgumentError` | `invalid` |
| `MissingInputError`, `NotFoundError`, `NotLoadedError` | `KeyError` | `missing-input`, `not-found`, `invalid` |
| `UnavailableError` | `IOError` | `unavailable` |
| `InternalError` | `RuntimeError` | `internal` |
| `WaitTimeoutError` | `Timeout::Error` | `cancelled`, with the code `bigip.wait.timeout` |
| `ConflictError` and its subclass `LostRaceError` | `StandardError` | `conflict` |
| `UnsupportedError`, `UnauthenticatedError`, `DeniedError`, `StaleError`, `RefusedError`, `ExhaustedError`, `DeadlineError`, `CancelledError`, `IntegrityError` | `StandardError` | The name of the class |
| `InDoubtError`, `PartialError` | `StandardError` | The class of the last cause |
| `UnknownError` | `StandardError` | A class that this version does not know. It is never retryable. |

Each class includes `BigIP::Error`, with `code`, `error_class`, `retry_advice`,
`retry_after`, `delivery`, `operation`, `target`, `device`, `source`, `native`,
`attempts`, `run_id`, `run`, `record` and `retryable?`. A `RefusedError` also
has `step`. `cause` has the error of the layer below. A `PartialError` has
`outcomes`, each name with nil for a success or its error, and `items`, the
error of each item that failed. It does not take the class of an item: handle
each item.

```ruby
begin
  tx.commit(timeout: 30)
rescue BigIP::WaitTimeoutError
  # The limit ended the wait, and the run continues. Wait for its outcome again.
  outcome = tx.run&.outcome
rescue BigIP::InDoubtError => error
  # The device possibly made the change. Keep the ID of the run, and do not send the change again.
  keep(error.run_id)
rescue BigIP::Error => error
  # This question tells if a second try of the same request is safe.
  raise unless error.retryable?
end
```

## Inspect configured TLS findings

Load the certificate files, SSL profiles and cipher settings into one view.
Include the parent profiles and any custom cipher groups and rules.

```ruby
view = device.load("sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl",
                   "ltm/cipher/group", "ltm/cipher/rule", whole: true, partial: true)
report = view.certificate_findings
report.certificates.each { |certificate| puts [certificate.path, certificate.position, certificate.expires_at].join(" ") }
report.unread.each { |file| warn "#{file.path}: #{file.reason}" }
view.ssl_profile_findings.each { |profile| puts [profile.path, profile.side, profile.cipher_kind, profile.ciphers].inspect }
```

Bundle positions start at one. Certificate expiry is a UTC `Time`.
An unresolved `post_quantum_groups` value is `nil`. A known profile with
no active post-quantum group returns an empty array. Both methods work from
the loaded view. Check its coverage before drawing conclusions about the device
and use a serving handshake to identify the certificate a listener presents.

## Read configured certificate expiry

Load the certificate-file kind into a view, then read the expiry inventory
without any further device requests.

```ruby
view = device.load("sys/file/ssl-cert", whole: true, partial: true)
inventory = view.certificate_expiry_inventory
inventory.files.each do |file|
  puts [file.key.name, file.expires_at || file.unavailable.state].join(" ")
end
```

Check `complete?` before treating an empty inventory as absence. A refused kind
has a source diagnostic when kept in a partial view. Each file has an exact
UTC `Time` or a typed unavailable reason. The report describes the configured
file and any file-level expiry for a bundle.

## Collect a fleet TLS receipt

Use `BigIP::TLSRollout.observe_serving` with the reviewed request, one enrolled
path, a literal listener socket address and PEM trust roots. When reviewing the
request, compute the trust revision with `BigIP::TLSRollout.serving_trust_revision(ca_pem)`.
The selected path determines the verification name and SNI.

```ruby
proof = BigIP::TLSRollout.observe_serving(
  request, path: path, endpoint: "192.0.2.10:443", ca_pem: ca_pem, timeout: 3
) do |connection|
  # Read independent appliance evidence using this live tuple and budget.
  member, selector = read_serving_attribution(connection.local, connection.peer, connection.remaining)
  BigIP::TLSRollout::Attribution.new(member: member, selector_digest: selector)
end
```

Leave either attribution field unset when it is unknown. The block borrows
the verified socket on the current Ruby thread. The receipt is frozen, uses
integer Unix seconds and can be passed directly to `BigIP::TLSRollout.verify`.

## Verify a fleet TLS rollout

Use `BigIP::TLSRollout.verify` with the approved request, observed configuration
inventory and independent handshakes. Each path names the physical member,
qualified listener and selection route. For a default-profile path without
SNI, set `selector: :default_profile` and omit `server_name`. Supply the
reviewed verification name for each path, including a default-profile path.
Use whole Unix seconds as integers for observation times and evaluation.

```ruby
require "bigip"

report = BigIP::TLSRollout.verify(request, inventory: inventory, handshakes: proofs, now: Time.now.to_i)
held_paths = report.selections.reject { |selection| selection.status == :verified }
```

A matching configured leaf can still produce `:wrong_served_leaf` when the
listener serves a fallback. Check `report.complete?` before completing the
rollout. `scope_holds` contains fleet-wide reasons to hold and `selections`
reports each path in request order. Verification uses the supplied evidence
in the native SDK and makes no device requests.

## Attribute a live TLS socket to a native listener

`TmshDriver#observe_tls_listener` runs the TLS handshake and the protected
management reads in one native call. Give it the enrolled `DeviceIdentity`,
exact `TcpListenerScope`, route domain and the approved
`BigIP::TLS::ListenerReview`. The review uses UTC `Time` bounds, explicit
root-set and optional leaf fingerprints as binary strings, and a timeout in
seconds. Set the listener owner for a floating scope.

The result owns its verified handshake, actual socket addresses and one TCP
row. An ambiguous row or failed member, ownership or listener check withholds
the evidence. Selector verification remains independent.

## Probe a serving TLS listener

```ruby
require "bigip"

evidence = BigIP::TLS.probe_handshake(
  endpoint, verification_name: "checkout.example", sni: :omit, ca_pem: ca_pem, timeout: 3
)
```

Pass a literal socket address with port and a positive timeout in seconds.
Use `:send` for named SNI and `:omit` for the default-profile path. Both verify
the DNS name against the explicit PEM trust roots.

The frozen observation owns the leaf DER, trust-root-set fingerprint and exact
UTC `Time`. The native call releases Ruby’s VM lock while it waits and sends no
application data. Certificate refusal raises `BigIP::IntegrityError` and an
exhausted deadline raises `BigIP::DeadlineError`. Independently attribute the
physical serving member when the socket address is shared.

[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Probe an application over HTTP

`BigIP::HTTPProbe.observe` uses this process's network and a literal socket
address. The HTTP authority is also the TLS verification name. Use
`http_host:` for an HTTP/1.x Host override when it differs from that authority.

```ruby
require "bigip"

response = BigIP::HTTPProbe.observe(
  "192.0.2.42:443", authority: "shop.example", vantage: "edge-west",
  scope_revision: "shop-v3", resource: "/health", ca_pem: File.read("site-ca.pem")
)
puts response.status
```

Choose `:http10`, `:http11`, `:http2` or `:http3` and `:head` or `:get`.
The defaults are `:http11`, `:head`, `:tls` and a five-second timeout.
TLS uses the public root set by default or the supplied PEM root set exclusively.
An optional `leaf_sha256:` pins the served certificate with 32 binary bytes.
Choose `trust: :plain` for cleartext HTTP/1.x or prior-knowledge HTTP/2.

The owned, frozen evidence includes the actual peer, local socket when available,
UTC start time, elapsed seconds as a `Rational`, protocol, status, ordered retained
headers and any verified TLS fingerprints. The SDK releases the VM lock while
waiting. It finishes at the headers and makes one attempt with no redirects or
protocol fallback. Protocol or trust failures raise the shared SDK error types.
Collect physical-member and selector attribution separately when a listener is shared.

[HTTP evidence contract](../../../docs/design/agent-sdk-acceptance.md#probe-an-exact-application-http-protocol)

## Inspect a verified TLS connection

Use `BigIP::TLS.inspect_handshake` when the leaf and an exact TCP row must
come from the same socket. The block sees the actual local and peer
addresses and can exchange reviewed application data before the SDK
closes the connection.

```ruby
require "bigip"

# The connection table needs the route domain of each address.
exact_endpoint = lambda do |socket_address|
  host = "#{socket_address.ip}%#{route_domain}"
  literal = socket_address.ip.include?(":") ? "[#{host}]:#{socket_address.port}" : "#{host}:#{socket_address.port}"
  BigIP::Endpoint.parse(literal)
end

# Do a TLS handshake. The library calls the block while the connection is open.
inspection = BigIP::TLS.inspect_handshake(
  endpoint, verification_name: "checkout.example", sni: :send, ca_pem: ca_pem, timeout: 5
) do |socket|
  # Find the same connection on the device, in the time that is left.
  tuple = BigIP::TcpTuple.new(client: exact_endpoint.call(socket.local),
                              listener: exact_endpoint.call(socket.peer))
  sample = driver.exact_tcp_connection(expected_member, tuple, providers: providers, timeout: socket.remaining)
  raise "Expected one flow, got #{sample.match}" unless sample.match == :unique

  sample
end
leaf_der = inspection.handshake.leaf_der
sample = inspection.result
```

This example requires an independently established physical member and a
direct path whose client-side tuple agrees with the device's view. A socket's
IPv6 `scope_id` identifies an interface. Use the device's routing configuration
to supply `route_domain`.

Call `read`, `write` and `flush` on the Ruby thread that runs the
block. Check the count after each write and bound management lookups with
`remaining`. Trust rejection skips the block. A late success raises
`BigIP::DeadlineError`. The SDK closes the socket before propagating Ruby
exceptions or nonlocal exits.

[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Stream a verified encrypted UCS

Construct a `BigIP::EncryptedUCSRequest` with the reviewed physical member
ID, TMOS version and build, and the acknowledged archive's basename, size
and SHA-256 digest. Pass private binary staging and a byte ceiling.

```ruby
receipt = File.open(private_staging, "wb", 0o600) do |output|
  device.download_encrypted_ucs(request, output, max_bytes: archive_budget)
end
# Publish staging after the call and close succeed.
```

A staging object implements `write(bytes)` and `flush`. Each write must
consume the entire binary string or raise. Callbacks run on the calling
Ruby thread. Flush runs after archive and device verification. Close and
discard staging on failure or interruption. Use the
[Adaptor transfer contract](../../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs)
for the REST carrier and transfer checks.
