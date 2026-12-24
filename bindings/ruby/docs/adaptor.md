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
| `device.key(kind, path)` | A `Key`. No I/O. Two keys with the same kind, name and parent are equal. |
| `key.part(kind, name)`, `key.parent` | The `Key` of a part, such as `pool.part("ltm/pool/members", "/Common/web1:80")`, for `tx.add` and `tx.delete`. The `Key` of its object |
| `device.load(kind: nil, keys: [], follow: [], whole: false, timeout: nil)` | A `View`. Give a kind, or keys, or both. |
| `device.statistics(view, kind, timeout: nil)` | A `Hash` with `authority`, `samples`, `unjoined` rows and `refused` fields. Requires a `View` from a load of that device. |
| `device.transaction(request_id: nil, owner: nil)` | A `Transaction`. No I/O. With an owner, a claim of another owner is the blocker `bigip.ownership.other`. With no owner, only unclaimed objects change. |
| `device.restore(stored)` | A `Transaction` from `tx.stored`, as a `Hash` or JSON text |
| `device.adopt(keys, owner:, actor:, approval:, managed: [], expected: nil, timeout: nil)` | A `Claim` for each key, in the journal. No write to the device. With `expected`, a change since that `View` raises `StaleError` with `bigip.adopt.changed`. |
| `device.claims(keys)` | The `Claim` of each key, or `nil`. Reads the journal only. |
| `device.relinquish(keys, owner:, actor:, approval:)` | Ends the claims, and gives them. No claim raises `NotFoundError` with `bigip.ownership.none`. |
| `claim.key`, `.owner`, `.managed`, `.revision`, `.digest`, `.actor`, `.approval`, `.at` | `managed` is empty for the full object. `revision` can be `nil`. |
| `view.get(key)`, `view[key]`, `view.fetch(key)` | The `Observation`, `nil`, or `KeyError` from `fetch` |
| `view.each`, `view.size`, `view.keys` | `View` is `Enumerable` |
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

## Transaction

| Call | Result |
|---|---|
| `tx.set(key, path, value)` | Sets a field. `nil` is not a value: use `clear`. |
| `tx.clear(key, path)` | Gives a field its default |
| `tx.pending(key, path, source)` | A value that another resource gives later |
| `tx.add(key, fields)` | Creates an object. A value can be a `BigIP::Pending`. |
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

Each edit returns the transaction.

## Typed classes for each kind

Each module of the catalogue, such as `ltm`, `net` or `sys`, has a file in
`bigip/model` and a module in `BigIP::Model`. Require the file to use the
module. Each kind has a class that reads an `Observation` of a view. Each kind
that the library can manage also has an edit class, which changes it through a
transaction.

```ruby
require "bigip"
require "bigip/model/ltm"

Ltm = BigIP::Model::Ltm
view = device.load(keys: [Ltm::Pool.key_of(device, "/Common/checkout")])
checkout = Ltm::Pool.all_in(view).fetch("/Common/checkout")
checkout.load_balancing_mode                   # "round-robin", or nil when it is not set
checkout.members["/Common/web1:80"].ratio      # 2

edit = Ltm::PoolEdit.new(tx, checkout.key)
edit.members["/Common/web1:80"].ratio = 5
edit.clear_description
```

- A field gives `nil` when it is not set or is null. A field that the load did
  not read raises `NotLoadedError`, so an absent value never looks empty.
- An integer is an `Integer`, a flag is `true` or `false`, and a list of links
  is a frozen `Array` of full paths. Each other field is a `String`.
- A field takes the name of the catalogue in snake case. A field with the name
  of a member, such as `name`, gets the suffix `_value`. A reserved word gets
  the suffix `_`, such as `end_`. A module of more than one word has a file in
  snake case and a module in Pascal case, such as `bigip/model/api_protection`
  and `BigIP::Model::ApiProtection`.
- Each field is a real method, and each object is frozen. There is no
  `method_missing`: a misspelt field raises `NoMethodError`.
- A field that the device sets has no edit. To clear a field, call its
  `clear_` method. An assignment of `nil` raises `ArgumentError`. An edit holds
  only changes: read a field from the view.
- The first require of a module builds its classes from the compiled catalogue
  of the native module. `sig/bigip/model` has the generated RBS signatures.
  `bigip-control-generate ruby bindings/ruby` writes the files and their
  signatures.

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
  outcome = tx.run&.outcome
rescue BigIP::InDoubtError => error
  keep(error.run_id)
rescue BigIP::Error => error
  raise unless error.retryable?
end
```
