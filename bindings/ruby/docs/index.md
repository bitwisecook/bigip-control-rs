# BIG-IP Ruby binding

[Read-only archive drivers](../../../reference/ruby/archive/index.html)

[Browse tmsh commands and topics](../../../reference/ruby/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../README.rdoc)

Put `bigip-control-bridge` on PATH or pass its executable path to BigIP::Client.
Load `lib/bigip.rb` with Ruby's load path. The binding uses JSON and Open3.

```ruby
require "bigip"
client = BigIP::Client.new
policy = client.invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }")
puts policy.fetch("mode")
```

Results are Ruby hashes and arrays with string keys. A protocol rejection
raises BigIP::BindingError. A subprocess failure raises IOError.

Render this guide and the API documentation using
`rdoc -i examples README.rdoc lib` from the Ruby wrapper directory.

## API reference

- [BigIP::Client](client.md)
- [BigIP::BindingError](binding-error.md)

[Operations and error codes](../../protocol/docs/README.md)

## Rehearse a failed DNS publication

![Ruby estate fixture applying LTM and DNS changes, then compensating in reverse order when publication is refused.](../examples/estate.svg)

Install the gem, put the bridge on PATH and run from the checkout.

```sh
ruby bindings/ruby/examples/estate.rb fixtures/estate/checkout-rehearsal.json rollback
```

<!-- example: source bindings/ruby/examples/estate.rb -->

## Plan a two-site canary

![Ruby plans an east canary followed by promotion at both sites.](../examples/canary.svg)

Run from the checkout with the gem and bridge installed.

```sh
ruby bindings/ruby/examples/rollout.rb fixtures/estate/checkout-two-site-release.json
```

<!-- example: source bindings/ruby/examples/rollout.rb -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Install the gem,
put the bridge on PATH, and run `ruby sample_connections.rb 19960` with
your listener port. The sample has native `IPAddr` endpoints and separate
counters for the client and origin legs.

<!-- example: source bindings/ruby/examples/sample_connections.rb -->

[Ruby API reference](../../../ruby-api/BigIP/ReadAdaptor.html#method-i-sample_connections)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Install the gem, put the
bridge on PATH and run `ruby pool_members.rb /Tenant/Apps/backend`.
Each member has a name, its parent pool and an optional endpoint with an
`IPAddr` value. The read raises `BigIP::BindingError` when the pagination
data is insufficient to verify completeness.

Pass `--with-monitor` to use `ManagedPool#read_configuration`. The
`PoolReadback` includes the revision, members and monitor policy. A
pool change during paging raises `BigIP::ProjectionUnavailable`.

<!-- example: source bindings/ruby/examples/pool_members.rb -->

[Ruby API reference](../../../ruby-api/BigIP/ManagedPool.html#method-i-members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Put the bridge on PATH
and run `ruby monitor_timing.rb /Common/tcp-check`.
`ManagedMonitor#read_timing` returns the integer durations in seconds and
their observation revision. Missing fields raise `BigIP::ProjectionUnavailable`.

<!-- example: source bindings/ruby/examples/monitor_timing.rb -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`ruby virtual_configuration.rb /Common/frontend`. The readback includes the typed listener,
optional default pool, ordered iRule links and one observation revision.

<!-- example: source bindings/ruby/examples/virtual_configuration.rb -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../../reference/ruby/rest/index.html).

With `bigip-control-bridge` on PATH, set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run from the repository root and supply a method, a route
template and any unescaped resource keys.

```sh
ruby -I bindings/ruby/lib bindings/ruby/examples/inspect_rest.rb GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Append query arguments as `NAME=VALUE` pairs after `--`. The program
prints the native HTTP status, repeated headers and exact response bytes.

<!-- example: source bindings/ruby/examples/inspect_rest.rb -->
