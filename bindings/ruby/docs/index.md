# BIG-IP Ruby binding

[Read-only archive drivers](../../../reference/ruby/archive/index.html)

[Browse tmsh commands and topics](../../../reference/ruby/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../README.rdoc)

Install the gem. Its native module runs each operation in the process of your program,
and is for one platform and one version of Ruby.

```ruby
require "bigip"

# Read a monitor rule. This step does not connect to a device.
policy = BigIP::MonitorPolicy.parse("min 1 of { /Common/tcp /Common/https }")
puts policy.mode, policy.minimum
```

`BigIP.invoke(operation, input)` runs one operation of the
[binding protocol](../../protocol/docs/README.md) that needs no device. Its result is Ruby
hashes and arrays with string keys. If the library refuses the operation, the call raises
`BigIP::BindingError`.

To render the README and the API reference, run `rdoc -i examples README.rdoc lib` in
the folder of the Ruby binding.

## Getting Started

[Run the offline Ruby exercises](getting-started.md) to read saved TLS evidence,
commit and restore a fixture pool change, and rehearse checkout publication.

- [Open an adaptor and change a pool](#open-an-adaptor-and-change-a-pool).
  [Review errors and recover the same run](checked-execution.md).
  The complete HTTPS listener lifecycle needs a separate replay of TLS asset
  staging, readback and dependency-ordered retirement.
- [Rehearse the checkout estate](#rehearse-a-failed-dns-publication).
  Follow the [shared placement and publication timeline](../../../docs/design/checkout-workload.md).
  The rehearsal proves a simulated result. A connected HA and GTM deployment
  needs live writer, peer and publication evidence.

- [Inspect a saved listener and its object evidence](archive-observation.md).

## Open an adaptor and change a pool

`BigIP::Adaptor` is the front door. Give `Adaptor.open` a `Hash` from each authority to a driver, or
to an `Array` of drivers in order.

```ruby
require "bigip"

Pool = BigIP::Model::Ltm::Pool

# Connect through HTTPS. The library asks for the password at each login, and does not keep it.
https = BigIP::Connection.https("bigip.example:443", "admin")
providers = BigIP::Providers.in_memory(credentials: ->(_authority, account) { vault.password(account) })
adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(https) }, providers: providers)
device = adaptor.device("east-a")

# Load one pool with its members. This is the only step that reads.
view = device.load(Pool.ref("/Common/checkout"), timeout: 30)
pool = view.fetch(Pool, "/Common/checkout")
puts pool.load_balancing_mode

# Write the change. Nothing goes to the device before the commit.
tx = device.transaction(request_id: "checkout-ratio-1")
tx.edit(pool) { |edit| edit.members["web1:80"].ratio = 5 }

# Read the baseline, and show each change before the commit.
tx.load
puts tx.preview.changes.map(&:classification)

# The commit refuses the change if another person changed the pool after the baseline.
outcome = tx.commit(timeout: 60)
puts outcome.committed?
```

- A load gives an immutable `View`. A `View` is `Enumerable` over its objects, and each kind
  has [its own class](adaptor.md#typed-classes-for-each-kind). A link leads to the other
  object. `object.observation` has the facts: the driver, the presence, the revision and the
  state of each field. Access to a view does no I/O.
- A `Connection` is the transport to one authority: `https`, `ssh`,
  `shell_over_rest`, `asm_shell`, `file`, `bytes`, `fixture` or `exchange`. It holds
  no password. A driver takes a connection: `RestDriver`, `TmshDriver` or
  `ArchiveDriver`. `TmuiDriver` is only the `tmui:` option of a REST or tmsh driver.
  `Connection.exchange` takes your HTTP client: an `Exchange`, an object with the
  method `call`, or a block. `Connection.fixture` takes a `FixtureDevice`, for tests.
  `ArchiveDriver` is read-only.
- An `Array` of drivers takes only REST and tmsh drivers, in their order. Else
  `Adaptor.open` raises `InvalidError` with `bigip.adaptor.drivers`.
- `Providers.in_memory` and `Providers.journal(directory)` set the journal. Give
  `secrets:` or a block for the resolver of secrets, and `credentials:` for the
  credentials function. A secret field takes a `SecretToken`. Only an exchange with
  `verifies_tls: true` gets the value.
- The edits of a transaction are `edit`, `set`, `clear`, `pending`, `add`, `delete`,
  `converge` and `secret`. They do no I/O, and each returns the transaction.
  `preview` and `check` do no I/O. `load`, `qualify`, `submit`, `commit` and
  `prepare` wait.
- `stored` gives the preview as a `Hash` with no secret. `device.restore(stored)`
  gives the same transaction in another adaptor or process.
- `device.adopt(keys, owner:, actor:, approval:)` records a `Claim` of each
  existing object in the journal, and writes nothing to the device. `managed:`
  limits the claim to these fields. `expected:`, a `View` of the review, raises
  `StaleError` when an object changed. `device.claims` reads the claims, and
  `device.relinquish` ends them. `device.transaction(owner:)` changes objects
  for that owner: a claim of another owner is the blocker
  `bigip.ownership.other`, and a commit raises `ConflictError`.
- `submit` gives a `Run`. `adaptor.run(id)` finds a run again, also from another
  process with the same journal. `adaptor.recover` continues each run that has no
  outcome.
- `prepare` gives a `Prepared`. It holds the locks and stops before the switch.
  `commit` sends the switch, and `stop` aborts. Each uses it up. `tx.hold_limit =`
  sets how long it waits for the program before it aborts.

### Waits and threads

- Each wait takes `timeout:` in seconds. The limit ends the wait and never the run.
  The wait raises `BigIP::WaitTimeoutError`, which is a `Timeout::Error`. After the
  admission, `tx.run` gives the run, and `run.outcome` waits again.
- Each wait releases the GVL, so other Ruby threads run during the wait. An interrupt,
  such as `Timeout.timeout` or Ctrl-C, ends the wait with its own exception.
- Each call of an exchange, a resolver or a credentials function runs in its own Ruby
  thread with the name `bigip-callbacks`. Thus they must be safe in threads. The end of
  a wait does not stop such a call, so give each one its own time limit.
- The library keeps each driver and resolver from the GC until it does not use it.

### Errors

Each error includes the module `BigIP::Error`, so `rescue BigIP::Error` catches all
of them. Each class also extends the built-in class with the same meaning:
`InvalidError` extends `ArgumentError`, `NotFoundError` extends `KeyError`, and
`UnavailableError` extends `IOError`.

- Each error has `code`, `error_class`, `retry_advice`, `retry_after`,
  `delivery`, `operation`, `target`, `device`, `source`, `native`, `attempts`
  and `record`. `cause` has the error of the layer below. `retryable?` is the
  one retry question.
- An `InDoubtError` extends only `StandardError`. An effect was possibly applied.
  Keep `run_id`, call `run.outcome` later, and never send the change again.
- A `PartialError` gives each item in `outcomes`. A `LostRaceError` gives the
  `winner`.
- If a driver or a resolver raises a `StandardError`, the library gets no answer.
  The exception is the `cause` of the error, and its text is not in the message. A
  `throw` or another exception goes on in the thread that waits.

The [tests](../test/adaptor/) use each call with the fixture device: one file for each
type, such as [transaction_test.rb](../test/adaptor/transaction_test.rb).
The RBS signatures are in [sig/bigip/adaptor.rbs](../sig/bigip/adaptor.rbs).

## API reference

- [BigIP::Adaptor](adaptor.md)
- [Raw operations of a driver](drivers.md)
- [BigIP::BindingError](binding-error.md)

[Operations and error codes](../../protocol/docs/README.md)

## Go from a virtual server to its certificate

The program loads the virtual servers of an archive. Then it goes from a virtual server through
its client SSL profile to the certificate and the key. It shows the serial number, and tells if
the two match. Run `ruby certificate_path.rb backup.ucs /Shop/checkout`.

<!-- example: source bindings/ruby/examples/adaptor/certificate_path.rb -->

## Rehearse a failed DNS publication

Use the saved [checkout fixture](../../../fixtures/estate/checkout-rehearsal.json)
and the [checkout timeline](../../../docs/design/checkout-workload.md#checkout-timeline).
The fixture stores device states in memory. Ruby runs each step
synchronously. You can inspect the preview before checking readiness.

<a id="verify-the-ruby-rollback"></a>

<!-- example-links: dynamic-ruby-estate -->

```ruby
require "bigip"

estate = BigIP::EstateFixture.new("fixtures/estate/checkout-rehearsal.json", reject_publication: true)
report = estate.check
abort "fixture has a blocker" unless report.ready?
result = estate.rehearse
abort "fixture did not finish" unless result.mode == :rolled_back && result.pending.empty?
```

[BigIP::EstateFixture#check](../../../ruby-api/BigIP/EstateFixture.html#method-i-check)
· [BigIP::EstateFixture#rehearse](../../../ruby-api/BigIP/EstateFixture.html#method-i-rehearse)
· [Estate contract](../../../docs/design/layers.md#estate-transactions)

Install the gem. Run the [complete script](../examples/estate/estate.rb)
from the source tree or unpacked manual:

```sh
ruby bindings/ruby/examples/estate/estate.rb fixtures/estate/checkout-rehearsal.json rollback
```

Expect `rolled_back`, with one refused Wide IP write and five
restorations in reverse order. The script checks that the pending
list is empty. Pass `preview` to inspect the plan without fixture writes.

<a id="ruby-checkout-fixture-diagram"></a>

![The Ruby estate fixture applies LTM and DNS changes. After a refused publication, it compensates in reverse order.](../examples/estate.svg)

<!-- example: source bindings/ruby/examples/estate/estate.rb -->

## Plan a two-site canary

![Ruby plans an east canary, then promotion at both sites.](../examples/canary.svg)

Install the gem. Then run this command from the repository root.

```sh
ruby bindings/ruby/examples/orchestrator/rollout.rb fixtures/estate/checkout-two-site-release.json
```

<!-- example: source bindings/ruby/examples/orchestrator/rollout.rb -->

## Sample a connection table

Install the gem. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby sample_connections.rb 19960` with your listener port.
The sample has native `IPAddr` endpoints, and separate counters for the client leg and
the origin leg.

<!-- example: source bindings/ruby/examples/profile/sample_connections.rb -->

[Ruby API reference](../../../ruby-api/BigIP/RestDriver.html#method-i-sample_connections)

## Look up connections across both legs

Pass a hash of endpoint roles and `BigIP::EndpointMatch` values. Include a
positive row budget. The driver requires every returned row to match the
scope and raises `BigIP::IntegrityError` on a mismatched reply.

```ruby
sample = driver.lookup_connections({
  client: BigIP::EndpointMatch.new(ip: IPAddr.new("192.0.2.80"), route_domain: 7),
  origin: BigIP::EndpointMatch.new(port: 8443)
}, max_rows: 200, providers: providers)
```

[Native Ruby lookup reference](../../../ruby-api/BigIP/RestDriver.html#method-i-lookup_connections)

## Count scoped persistence records

Call `device.persistence_count` through a protected tmsh driver. Use a
`BigIP::Address` to preserve an explicit route domain, including zero.

```ruby
query = BigIP::Adaptor::PersistenceQuery.new(
  BigIP::Address.parse("2001:db8::1%0"), by: :pool_member, pool: "/Tenant/App/web", port: 8443
)
count = device.persistence_count(query, timeout: 5)
```

Use `:client` or `:node` to count by address. The result retains the query,
physical member, running build, host read time and exact `Integer` count.
An incomplete reply raises `BigIP::IntegrityError`.

[Native Ruby persistence reference](../../../ruby-api/BigIP/Device.html#method-i-persistence_count)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Install the gem. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby declared.rb /Common/shop`.

`Declaration.plan` opens no connection. For the plan that goes back, exchange
the two declarations. Draft changes with `device.declared_workload(document, owner: owner)`.
Use a durable journal, load the baseline and review the preview before committing.

`Declaration#compare` compares it with a saved response.
`DeclaredPlan#rehearse` runs a plan on a device in memory. A `DeclarationError` has
the `reason`, and a `DeclaredApplyError` has the `outcome`.

<!-- example: source bindings/ruby/examples/driver/declared.rb -->

[Ruby API reference](../../../ruby-api/BigIP/RestDriver.html#method-i-check_declared) · [Rules and limits](../../protocol/docs/declared.md)

## Deploy an AS3 tenant or an application of FAST

`device.as3_workload` plans one tenant of an AS3 declaration as a transaction. The
declaration is a Hash or its JSON text. AS3 owns the full partition of the tenant,
and deletes each object that is there and not in the declaration. Call `compare`
before the preview: only a comparison on the device shows what AS3 changes.

```ruby
# Make a transaction for the tenant. This step does not use the device.
change = device.as3_workload(declaration, tenant: "Shop", owner: "example-shop")

# Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
change.compare
change.tenant_reviews.each { |review| puts review.changes }
```

A word that the gem knows is a Symbol, such as `:create`. For FAST,
`device.fast_render` renders a template, and `device.fast_workload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](../examples/adaptor/as3_tenant.rb) has all the steps. The
[guide](../../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

`BigIP::Document` has a module for each engine: `As3`, `Onboarding` (DO), `Fast`, `Iapps`, `IappsLx` and
`DeclarativeApi`. Each block of a document is an object of its class, and each property has its type. No
call here uses a device.

```ruby
As3 = BigIP::Document::As3

# Read the declaration, and show what does not follow the types of AS3.
declaration = As3.parse(File.read("declaration.json"))
declaration.findings.each { |finding| puts finding }

# Find each HTTPS service, in all tenants and applications, and follow its link to a pool.
declaration.all(As3::ServiceHttps).each do |service|
  case service.pool
  in As3::Pool => pool then puts "#{pool.node}: #{pool.load_balancing_mode}"
  in BigIP::Document::DeviceLink => link then puts "on the device: #{link}"
  in nil then puts "no pool"
  end
end
```

- A name is in snake case: `serverTLS` is `server_tls`. A known word is a Symbol.
- A property that is not there gives its default, or `nil`. `block.node.given?("label")` tells if the document gives it.
- A read of a value of a wrong type raises `BigIP::InvalidError`, and a read of a link to nothing raises `BigIP::NotFoundError`.
- `node` has the place of a block: `path`, `name`, `parent`, `json` and `used_by`. `tenant.objects` has the objects with free names.
- `link.find(view)` gives the object of a `DeviceLink` in a view that you loaded.
- `block.object` of a DO document, and `resource.object` of a Declarative API document, is the native object that the block sets.
- `As3.parse(json, As3::Pool)` reads one block that is not in a whole document.

[Example](../examples/document/as3_service.rb)

## Use secrets

Give the durable journal a resolver with `Providers.journal`. Stage a
`SecretToken` with `Transaction#secret` and explicitly accept the irreversible
step before committing.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and
`SECRETS_DIRECTORY`. Then run
`ruby write_secret.rb "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/ruby/examples/secret/write_secret.rb -->

A resolver is an object with the method `resolve`, or a `Proc` or `Method`. It returns a
`String` or a `SecretValue`, or `nil` if it does not have the secret. This one reads
Vault with the gem `vault`:

```ruby
# This resolver reads each secret from Vault. The location has the path and the field.
class VaultSecretResolver
  def initialize(client)
    @client = client
  end

  def resolve(lookup)
    path, field = lookup.location.split("#", 2)
    mount, path = path.split("/", 2)
    @client.kv(mount).read(path, lookup.version)&.data&.fetch(field.to_sym, nil)
  end
end

# Give the resolver to the providers. The library calls it just before it sends a change.
providers = BigIP::Providers.journal(journal, secrets: VaultSecretResolver.new(Vault::Client.new))
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a resolver for each kind of source in the map, and
`for_application` gives the resolver for a driver. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the reason
for a refusal.

Run `ruby secrets.rb agent.toml manifest.json`.

<!-- example: source bindings/ruby/examples/secret/secrets.rb -->

With a block, `get` clears the `SecretValue` at the end of the block. `reveal` returns a
copy, which stays in memory until Ruby uses that memory again. The checked
transaction resolves its token immediately before submitting the change.

Ruby API reference: [Transaction#secret](../../../ruby-api/BigIP/Transaction.html#method-i-secret),
[resolvers](../../../ruby-api/BigIP/RestDriver.html),
[SecretAgent](../../../ruby-api/BigIP/SecretAgent.html) and
[SecretError](../../../ruby-api/BigIP/SecretError.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Install the gem. Then run
`ruby tmsh_change.rb /Common/web "Web service"`.

<!-- example: source bindings/ruby/examples/driver/tmsh_change.rb -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- An `Array` in the arguments is a list or a group of settings. A `SecretToken` is the place
  for a secret, and only SSH accepts it.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to a block.
- A `TmshError` has the `delivery`, which tells how far the change came.

[Ruby API reference](../../../ruby-api/BigIP/TmshWriter.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write an exchange in Ruby

To send iControl REST requests with your own HTTP client, give a block to
`BigIP::Exchange`, or an object with the method `call`. It gets a
`BigIP::RestRequest` and returns an array with the status, the headers and the body. The
library makes the requests, checks the answers and puts the value of each secret in the
request.

The example uses `Net::HTTP`. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SHOP_CHECKOUT_PROBE`. Run
`ruby driver.rb /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/ruby/examples/transport/driver.rb -->

- Send each request one time, with a time limit, and do not follow a redirect.
- If the exchange raises an exception, the library reports that the result is not known.
  The exception is the `cause`, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the body after the call.
- Without a native module for your platform and version of Ruby, `Exchange.new` raises
  `LoadError`. [Build the module](../../../docs/build-bindings.md#native-modules-for-your-own-driver)
  for other ones.
- Each call runs in its own Ruby thread, so the exchange must be safe in threads.

[Ruby API reference](../../../ruby-api/BigIP/Exchange.html)

## Read a pool's configured members

Install the gem. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby pool_members.rb /Tenant/Apps/backend`. The script
loads the pool with its members, and reads the fields with the
[typed classes](adaptor.md#typed-classes-for-each-kind). If the device does not give one
clear list, the members are not known, and the script stops.

With `--with-monitor`, the script also shows the monitor policy and the revision. They are
from the same load as the members.

<!-- example: source bindings/ruby/examples/adaptor/pool_members.rb -->

[Ruby API reference](../../../ruby-api/BigIP/Device.html#method-i-load)

## Read TCP monitor timing

Install the gem. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby monitor_timing.rb /Common/tcp-check`.
The interval and
the timeout are integers in seconds. The revision is from the same load.

<!-- example: source bindings/ruby/examples/adaptor/monitor_timing.rb -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`ruby virtual_configuration.rb /Common/frontend`. The script shows the listener,
the optional default pool, the iRules in their order and the revision. To read through
tmsh over HTTPS, add `--tmsh`.

<!-- example: source bindings/ruby/examples/adaptor/virtual_configuration.rb -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../../reference/ruby/rest/index.html).

Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run the script from the repository root. Its arguments are a method, a
route template and the resource keys. Do not escape the keys.

```sh
ruby -I bindings/ruby/lib bindings/ruby/examples/driver/inspect_rest.rb GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

After `--`, give query arguments as `NAME=VALUE` pairs. The script prints the native
HTTP status, all the headers and the exact bytes of the response.

<!-- example: source bindings/ruby/examples/driver/inspect_rest.rb -->
