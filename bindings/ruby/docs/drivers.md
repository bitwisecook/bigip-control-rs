# Raw operations of a driver

[Ruby manual](index.md#api-reference)

A [RestDriver](../../../ruby-api/BigIP/RestDriver.html) or a
[TmshDriver](../../../ruby-api/BigIP/TmshDriver.html) can issue a direct
request. The returned status describes that request. It does not create
a checked transaction or a run record. For a managed change with
qualification and inverse, use a [transaction](adaptor.md#transaction).

<a id="ruby-raw-driver-layers"></a>

<!-- diagram: linked control-layers -->

![A direct request uses the driver and transport. A checked change also uses the adaptor and journal.](../../../docs/guides/control-layers.svg)

## Read one route on a fixture

Create a `RestRoute` with the catalogue path. `request_target` encodes
the path locally. `get` sends the request to the transport. This
complete example keeps the transport in the Ruby process:

<a id="read-a-canned-rest-reply"></a>

<!-- example-links: dynamic-ruby-raw-route -->

```ruby
require "bigip"

fixture = BigIP::FixtureDevice.with_pool("/Common/web", [["/Common/node:80", 2]])
driver = BigIP::RestDriver.new(BigIP::Connection.fixture(fixture))
route = driver.route("/mgmt/tm/ltm/pool/{resource-id}", "/Common/web")
puts route.request_target
response = route.get
body = response.json
puts response.status, body.fetch("fullPath")
```

Save the snippet as `read-route.rb` and run `ruby read-route.rb` with
the gem installed. Expect `/mgmt/tm/ltm/pool/~Common~web`, `200` and `/Common/web`.
Use the [complete route encoding example](../examples/driver/rest_target.rb)
to check names with a folder, a route domain or query text.

Each operation takes `providers:`, whose credentials function gives the password of the
account, and `timeout:`, the limit of the wait in seconds. A driver over an exchange needs
no credentials function.

| Call | Result |
|---|---|
| `driver.route(template, *parameters, providers: nil, timeout: nil)` | A `RestRoute`, with `get`, `head`, `options` and `request_target`. Only `get`, `head` and `options` send. |
| `BigIP::RestRoute.request_target(template, *parameters, query: {})` | The encoded target. No I/O. |
| `driver.sample_rule_timing(path, providers: nil, timeout: nil)` | A `TimingSample` |
| `driver.sample_connections(listener_port, providers: nil, timeout: nil)` | A `ConnectionSample` |
| `driver.lookup_connections(endpoints, max_rows:, providers: nil, timeout: nil)` | A scoped `ConnectionLookupSample` |
| `driver.declared_applications(providers: nil, timeout: nil)` | The `DeclaredApplications` of the device |
| `driver.declared_application(application, providers: nil, timeout: nil)` | A `DeclaredApplicationRead` |
| `driver.check_declared(plan, providers: nil, timeout: nil)` | A `DeclaredCheck`: what prevents the plan. Changes nothing. |
| `tmsh.read(query, providers: nil, timeout: nil)` | The `TmshOutput` of a `TmshQuery` |
| `tmsh.writer(limit: 30, providers: nil)` | A `TmshWriter`. `limit:` is the longest time for one change, in seconds. |

If a request fails, or the device changes during a sample, the operation raises
[BindingError](binding-error.md). If the exchange raised an exception, that is the `cause`.
After the limit, the operation raises `WaitTimeoutError`.

## Operations without a device

These run in the process of your program, and open no connection.

| Call | Result |
|---|---|
| `BigIP.invoke(operation, input)` | The result of one operation of the [binding protocol](../../protocol/docs/README.md) |
| `BigIP::Endpoint.parse(source)`, `BigIP::Endpoint.parse_all(sources)` | An `Endpoint`, or an `Array` in the same order |
| `BigIP::MonitorPolicy.parse(expression)` | A `MonitorPolicy` |
| `BigIP::RuleTiming.parse(rule, document)` | The `RuleTiming` of a saved response |
| `BigIP::Declaration.plan(previous: nil, desired: nil)` | A `DeclaredPlan` |
| `declaration.compare(response)`, `plan.rehearse(current: nil, fault: nil)` | A `ComparedApplication`, and an `AppliedDeclaration` from a device in memory |
| `release.plan` | A `ReleasePlan` |
| `BigIP::EstateFixture.new(path, reject_publication: false, agents: nil)` | An `EstateFixture` |
| `BigIP::EstateFixture.secrets(manifest)` | The tokens that the agent of each authority must supply |
| `BigIP::SecretMap.parse(source)` | A `SecretMap`, from TOML text or a `Hash` |


## Project a running REST collection

Read selected catalogue fields in one partition using the native REST driver.

```ruby
inventory = driver.inventory(authority: "site", kind: "ltm/monitor/http", partition: "Common",
                             fields: ["interval"], page_size: 100, max_rows: 1000)
inventory.observations.each { |row| puts [row.key.name, row.revision, row.field("interval")&.value].inspect }
```

The result holds immutable observations and a UTC capture time, physical
member, version and build. An over-budget collection raises an SDK error.
Use the rows for discovery and load fresh adaptor evidence for checked
changes.

## Read RRD history

Pass a BigIP::RrdQuery to BigIP::RestDriver#rrd_history. Choose :cpu, :memory,
:throughput or :connections and specify whole-second Time values and a
positive resolution in seconds. Start is exclusive and finish is inclusive.
The login needs access to the REST shell utility.

The returned BigIP::RrdSample contains the verified appliance, UTC read start,
columns and frozen timestamped rows. Unknown readings are nil. The archive's
observed cadence can differ from the requested resolution.


## Page a captured inventory

Capture related collections with `inventory_snapshot`. Captures agree on
authority, physical member, software version and build. Duplicate object keys
raise an SDK error. Observation and link lookups use the captured evidence.

```ruby
# Read the virtual servers and the pools one time.
snapshot = driver.inventory_snapshot([
  BigIP::InventoryRequest.new(authority: "site", kind: "ltm/virtual", partition: "Common",
                             fields: ["default-pool"]),
  BigIP::InventoryRequest.new(authority: "site", kind: "ltm/pool", partition: "Common")
])
# Go through the virtual servers of the snapshot, 100 at a time.
scan = snapshot.scan("ltm/virtual", fields: ["default-pool"])
page = scan.page(100)
page.rows.each { |row| puts row.key.name }
# The cursor is there only if there are more objects.
if page.next_cursor
  following = scan.page(100, after: page.next_cursor)
end
```

A scan can outlive its snapshot. A nil field selection keeps all observed
fields. An empty array keeps identity and provenance. Paging sends no device
requests. A cursor resumes only its original scan, and a failed page leaves
the cursor usable. A nil next cursor marks exhaustion. Check `scan.coverage?`
separately for source coverage.

## Refresh selected inventory collections

Use `driver.inventory_set` to capture a fixed plan on one verified REST
member. Pass the affected collection scopes to `refresh`. A successful
refresh publishes one revision. A failed or timed-out refresh leaves the
previous revision available.

```ruby
request = BigIP::InventoryRequest.new(
  authority: "site", kind: "ltm/pool", partition: "Common", fields: ["description"]
)
set = driver.inventory_set([request])
scope = BigIP::InventoryScope.new(kind: "ltm/pool", partition: "Common")
set.refresh([scope], timeout: 3)
pinned = set.snapshot
capture = set.projection(scope)
```

A snapshot supports local scans and links. A projection gives the retained
observations and capture time of one collection. Both can outlive the set.
