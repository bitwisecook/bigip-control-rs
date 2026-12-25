# BigIP::Adaptor

[Ruby manual](index.md#api-reference)

The front door. It needs the native module of the gem. Without it, `Adaptor.open`
raises `LoadError`. A wait takes `timeout:` in seconds, and `nil` has no limit.

## Waits

- Each call that does I/O waits on a call of the library. `timeout:` is the
  limit of that call.
- A wait releases the GVL, so other Ruby threads run.
- `Thread#raise`, `Thread#kill`, `Timeout.timeout` and Ctrl-C end a wait
  promptly, with their own exception. A trap that raises nothing ends the
  wait with `CancelledError`.
- The limit or an interrupt ends the wait, never the run. After the admission,
  `tx.run` gives the run, and `run.outcome` waits again.
- Exchanges, resolvers and credentials functions run in Ruby threads with the name
  `bigip-callbacks`, never in the thread that waits. Each call has its own thread, so they must be safe in threads.
  The end of a wait does not stop such a call. A `StandardError` of an
  exchange is the `cause` of the error of the wait. Another exception, or a `throw`, goes on in the thread that waits.
  With waits in more than one thread on one adaptor, the binding cannot find the
  wait of an exception, and the error has no `cause`.

## Adaptor

| Call | Result |
|---|---|
| `BigIP::Adaptor.open(drivers, providers: nil)` | An `Adaptor`. `drivers` is a `Hash` from each authority to a driver, or to an `Array` of drivers in order. |
| `adaptor.device(authority)` | A `Device`. No I/O. |
| `adaptor.run(id)` | The `Run` of an ID, from the journal |
| `adaptor.recover` | An `Array` of `RunStatus`, for each run that the call continued |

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
| `BigIP::RestDriver.new(connection, tmui: nil, name: nil)` | The iControl REST driver, for reads and writes |
| `BigIP::TmshDriver.new(connection, tmui: nil, asm: nil, shell: nil, name: nil)` | The tmsh driver, for reads and writes. `shell:` is for ZoneRunner. |
| `BigIP::TmctlDriver.new(shell, name: nil)` | Reads statistics over a shell. Pair it with a REST or tmsh configuration driver. |
| `BigIP::ArchiveDriver.new(connection, format: nil, passphrase: nil, name: nil)` | The archive driver. Read-only. `format:` is `:scf`, `:ucs` or `:qkview`, and without one the driver infers it. `passphrase:` is the `SecretToken` of an encrypted UCS. |
| `BigIP::CachedDriver.new(driver, max_age:, max_bytes: 64 << 20)` | A [cache](#use-a-cache-and-a-list-of-drivers) in front of any driver. `max_age:` is in seconds. |
| `BigIP::DriverList.new(*drivers)` | One driver from a [list](#use-a-cache-and-a-list-of-drivers) of drivers that reach the same device |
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

A live driver `Array` may contain REST and tmsh drivers and tmctl for statistics.
A configuration read uses the next driver
only when the driver before it did not send. A write goes through the first
driver that carries the whole change, as one switch. When no driver carries it,
it runs as ordered groups, each in its own native transaction: `preview.groups`
lists them, and the commit needs `tx.accept_ordered`. When two drivers give a
field with different values, the view keeps the value of the first driver.

## Device and View

| Call | Result |
|---|---|
| `device.authority` | The authority |
| `device.key(kind, path)`, `Ltm::Pool.ref(path)` | A `Key`. No I/O. Two keys with the same kind, name and parent are equal. |
| `key.part(kind, name)`, `key.parent` | The `Key` of a part, such as `pool.part("ltm/pool/members", "/Common/web1:80")`, for `tx.add` and `tx.delete`. The `Key` of its object |
| `device.load(*targets, follow: [], whole: false, partial: false, max_age: nil, timeout: nil)` | A `View`. A target is a class or a kind for every object of it, or a `Key` or an object. `follow` has link paths, such as `"default_pool.monitor"`. With `partial`, `view.refused` has each kind that the device refused. |
| `device.names(kind, timeout: nil)` | The `Key` of each object of a class or a kind, without its settings |
| `device.caches`, `device.clear_caches` | The `CacheStatus` of each cache in the driver, with `entries`, `bytes`, `hits`, `misses` and `writes`. The second empties them. |
| `device.identity`, `device.access` | A `DeviceIdentity` with `version` and `build`. An `AccountAccess` with `account`, `shell`, `roles` and `sees_all_partitions?`, or `nil` for an archive |
| `device.statistics(view, kind, timeout: nil)` | A `Hash` with `authority`, `samples`, `unjoined` rows and `refused` fields. Requires a `View` from a load of that device. |
| `device.transaction(request_id: nil, owner: nil)` | A `Transaction`. No I/O. With an owner, a claim of another owner is the blocker `bigip.ownership.other`. With no owner, only unclaimed objects change. |
| `device.restore(stored)` | A `Transaction` from `tx.stored`, as a `Hash` or JSON text |
| `device.adopt(keys, owner:, actor:, approval:, managed: [], expected: nil, timeout: nil)` | A `Claim` for each key, in the journal. No write to the device. With `expected`, a change since that `View` raises `StaleError` with `bigip.adopt.changed`. |
| `device.claims(keys)` | The `Claim` of each key, or `nil`. Reads the journal only. |
| `device.relinquish(keys, owner:, actor:, approval:)` | Ends the claims, and gives them. No claim raises `NotFoundError` with `bigip.ownership.none`. |
| `claim.key`, `.owner`, `.managed`, `.revision`, `.digest`, `.actor`, `.approval`, `.at` | `managed` is empty for the full object. `revision` can be `nil`. |
| `view.all(Ltm::Pool)` | A frozen `Hash` from each full name to its object. An empty one is a proof that the device has none. |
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

A statistics sample includes the full object key, source, and values by statistic ID. Ruby keeps
large integer counters exact. Unknown `time_unix_ns` and `epoch` are `nil`. A known time is decimal
text containing the signed Unix nanoseconds.

## Use a cache and a list of drivers

A cache and a list are drivers too, so they nest in any order:

| Tree | Use |
| --- | --- |
| `BigIP::DriverList.new(rest, tmsh)` | A read uses the first driver that answers. The next driver gives the fields that the first does not give, and answers if a request to the first was not sent. A write goes through the first driver that can carry it. |
| `BigIP::CachedDriver.new(driver, max_age: 300)` | `device.load` and `device.names` can give an answer that the cache kept. |
| `BigIP::DriverList.new(BigIP::CachedDriver.new(rest, max_age: age), tmsh)` | Only the answers of iControl REST are kept. |
| `BigIP::CachedDriver.new(BigIP::DriverList.new(rest, tmsh), max_age: age)` | The joined answers are kept. |

This program puts a cache in front of a list:

<!-- example: source bindings/ruby/examples/adaptor/cached_drivers.rb -->

- **A cache is your choice.** Without one, nothing is kept. You give the maximum age, and
  the memory if 64 MiB is not right. The data is in memory only, and secret values are not
  in it.
- **A write never uses a cache.** A transaction, its readback, an adoption and a recovery
  read from the device. Each write, file transfer and ConfigSync push of this adaptor
  empties the caches of all its devices. While a write runs or is in doubt, the caches of
  its device give nothing.
- **A cache does not see a change by another program,** such as the Configuration utility
  or a ConfigSync that starts on a peer. Give `load` a
  shorter `max_age:` in seconds, or 0 for an answer of the device. `device.clear_caches` empties the
  caches.
- **A view can have answers of different ages.** `view.read_at` gives the time of the oldest one.
- **An archive does not go into a cache.** The driver opens the file one time, so open a
  new adaptor for a file that changed.
- **All drivers of a list must reach one device.** The list compares the version, the build
  and the base MAC before it uses a second driver, and before each write. If they are
  different, the code is `bigip.device.identity-changed`. If the account of a driver cannot
  see the base MAC, that driver cannot write in a list. The code is
  `bigip.device.identity-unknown`.
- **Each driver has a name,** such as `rest` or `tmsh`, and the journal keeps the name for
  each change. Give a second driver of the same type a name with `name:`. A recovery uses
  the driver with that name. A cache and a list have no name.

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
