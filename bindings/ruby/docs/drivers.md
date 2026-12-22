# Raw operations of a driver

[Ruby manual](index.md#api-reference)

A `RestDriver` or a `TmshDriver` also works without an `Adaptor`. Its raw operations read
a catalogue route, a tmsh component, a sample or a declared application, and `writer` sends
tmsh changes. They have no plan, no journal and no revert. To change an object that the
catalogue has, use a [transaction](adaptor.md#transaction).

```ruby
require "bigip"

driver = BigIP::RestDriver.new(BigIP::Connection.https("bigip.example:443", "admin"))
providers = BigIP::Providers.in_memory(credentials: ->(_authority, account) { vault.password(account) })
response = driver.route("/mgmt/tm/ltm/pool/{resource-id}", "/Common/web", providers: providers).get
puts response.status, response.json
```

Each operation takes `providers:`, whose credentials function gives the password of the
account, and `timeout:`, the limit of the wait in seconds. A driver over an exchange needs
no credentials function.

| Call | Result |
|---|---|
| `driver.route(template, *parameters, providers: nil, timeout: nil)` | A `RestRoute`, with `get`, `head`, `options` and `request_target`. Only `get`, `head` and `options` send. |
| `BigIP::RestRoute.request_target(template, *parameters, query: {})` | The encoded target. No I/O. |
| `driver.sample_rule_timing(path, providers: nil, timeout: nil)` | A `TimingSample` |
| `driver.sample_connections(listener_port, providers: nil, timeout: nil)` | A `ConnectionSample` |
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
