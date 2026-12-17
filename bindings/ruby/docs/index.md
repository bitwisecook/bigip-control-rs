# BIG-IP Ruby binding

[Read-only archive drivers](../../../reference/ruby/archive/index.html)

[Browse tmsh commands and topics](../../../reference/ruby/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../README.rdoc)

Put `bigip-control-bridge` on PATH, or pass the path of the executable to
`BigIP::Client`. Load `lib/bigip.rb` from the Ruby load path. The binding uses the JSON
and Open3 libraries.

```ruby
require "bigip"
client = BigIP::Client.new
policy = client.invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }")
puts policy.fetch("mode")
```

The results are Ruby hashes and arrays with string keys. If the bridge rejects the
operation, the call raises `BigIP::BindingError`. If the subprocess fails, the call
raises `IOError`.

To render the README and the API reference, run `rdoc -i examples README.rdoc lib` in
the folder of the Ruby binding.

## API reference

- [BigIP::Client](client.md)
- [BigIP::BindingError](binding-error.md)

[Operations and error codes](../../protocol/docs/README.md)

## Rehearse a failed DNS publication

![The Ruby estate fixture applies LTM and DNS changes. After a refused publication, it compensates in reverse order.](../examples/estate.svg)

Install the gem and put the bridge on PATH. Then run this command from the repository
root.

```sh
ruby bindings/ruby/examples/estate/estate.rb fixtures/estate/checkout-rehearsal.json rollback
```

<!-- example: source bindings/ruby/examples/estate/estate.rb -->

## Plan a two-site canary

![Ruby plans an east canary, then promotion at both sites.](../examples/canary.svg)

Install the gem and the bridge. Then run this command from the repository root.

```sh
ruby bindings/ruby/examples/orchestrator/rollout.rb fixtures/estate/checkout-two-site-release.json
```

<!-- example: source bindings/ruby/examples/orchestrator/rollout.rb -->

## Sample a connection table

Install the gem and put the bridge on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby sample_connections.rb 19960` with your listener port.
The sample has native `IPAddr` endpoints, and separate counters for the client leg and
the origin leg.

<!-- example: source bindings/ruby/examples/profile/sample_connections.rb -->

[Ruby API reference](../../../ruby-api/BigIP/ReadAdaptor.html#method-i-sample_connections)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Install the gem and put the bridge on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby declared.rb /Common/shop`.

`Client#plan_declared` opens no connection. For the plan that goes back, exchange
the two declarations. A write is possible only on BIG-IP 21.1.0.4, build 0.0.3. On each
other build, `--apply` raises a
`BindingError` with the code `deployment_blocked` and sends nothing.

`Client#compare_declared` compares a declaration with a saved response.
`Client#rehearse_declared` runs a plan on a device in memory. A `DeclarationError` has
the `reason`, and a `DeclaredApplyError` has the `outcome`.

<!-- example: source bindings/ruby/examples/driver/declared.rb -->

[Ruby API reference](../../../ruby-api/BigIP/ReadAdaptor.html#method-i-check_declared) · [Rules and limits](../../protocol/docs/declared.md)

## Use secrets

Give the driver a resolver. The adaptor and everything above it have only a
`SecretToken`, and the driver gets the value immediately before it sends the change.
The example writes a password to a monitor, and makes sure that the device encrypted it.

Install the gem and put the bridge on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME`,
`BIGIP_PASSWORD` and `SECRETS_DIRECTORY`. Then run
`ruby write_secret.rb "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/ruby/examples/secret/write_secret.rb -->

A resolver is an object with the method `resolve`, or a `Proc` or `Method`. It returns a
`String` or a `SecretValue`, or `nil` if it does not have the secret. This one reads
Vault with the gem `vault`:

```ruby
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

driver = BigIP::RestDriver.new(host: host, username: user, password: password,
                               secrets: VaultSecretResolver.new(Vault::Client.new))
```

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a resolver for each kind of source in the map, and
`for_application` gives the resolver for a driver. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the reason
for a refusal.

Run `ruby secrets.rb agent.toml manifest.json`.

<!-- example: source bindings/ruby/examples/secret/secrets.rb -->

With a block, `get` clears the `SecretValue` at the end of the block. `reveal` returns a
copy, which stays in memory until Ruby uses that memory again. The driver gives the value
to the bridge on its standard input.

Ruby API reference: [write_secret](../../../ruby-api/BigIP/ReadAdaptor.html#method-i-write_secret),
[resolvers](../../../ruby-api/BigIP/RestDriver.html),
[SecretAgent](../../../ruby-api/BigIP/SecretAgent.html) and
[SecretError](../../../ruby-api/BigIP/SecretError.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Install the gem and put the bridge on PATH. Then run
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

## Write a driver in Ruby

To send iControl REST requests with your own HTTP client, give a block to
`BigIP::CustomRestDriver`, or an object with the method `call`. It gets a
`BigIP::RestRequest` and returns an array with the status, the headers and the body. The
library makes the requests, checks the answers and puts the value of each secret in the
request.

The example uses `Net::HTTP`. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SHOP_CHECKOUT_PROBE`. Run
`ruby driver.rb /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/ruby/examples/transport/driver.rb -->

- Send each request one time, with a time limit, and do not follow a redirect.
- If the driver raises an exception, the library reports that the result is not known.
  The exception is the `cause`, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret. The library
  overwrites the body after the call.
- The driver needs the native module of the gem, which is for one platform and one
  version of Ruby. Without it, `CustomRestDriver.new` raises `LoadError`. [Build the
  module](../../../docs/build-bindings.md#native-modules-for-your-own-driver) for other
  ones.
- The library calls the driver in the thread that uses the adaptor. Operations that do
  not use a device continue to use the bridge.
- `apply_declared` and an estate need a driver of the library.

[Ruby API reference](../../../ruby-api/BigIP/CustomRestDriver.html)

## Read a pool's configured members

Install the gem and put the bridge on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby pool_members.rb /Tenant/Apps/backend`. Each member has
a name, its pool and an optional endpoint with an `IPAddr` value. If the page data does
not prove that the collection is complete, the read raises `BigIP::BindingError`.

With `--with-monitor`, the script calls `ManagedPool#read_configuration`. The
`PoolReadback` has the revision, the members and the monitor policy. If the pool changes
between the pages, the read raises `BigIP::ProjectionUnavailable`.

<!-- example: source bindings/ruby/examples/adaptor/pool_members.rb -->

[Ruby API reference](../../../ruby-api/BigIP/ManagedPool.html#method-i-members)

## Read TCP monitor timing

Install the gem and put the bridge on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Then run `ruby monitor_timing.rb /Common/tcp-check`.
`ManagedMonitor#read_timing` returns the interval and the timeout as integers in
seconds, with their revision. If a field is absent, it raises
`BigIP::ProjectionUnavailable`.

<!-- example: source bindings/ruby/examples/adaptor/monitor_timing.rb -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`ruby virtual_configuration.rb /Common/frontend`. The result has the typed listener, the
optional default pool, the ordered iRule links and one revision.

<!-- example: source bindings/ruby/examples/adaptor/virtual_configuration.rb -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../../reference/ruby/rest/index.html).

Put `bigip-control-bridge` on PATH. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`. Run the script from the repository root. Its arguments are a method, a
route template and the resource keys. Do not escape the keys.

```sh
ruby -I bindings/ruby/lib bindings/ruby/examples/driver/inspect_rest.rb GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

After `--`, give query arguments as `NAME=VALUE` pairs. The script prints the native
HTTP status, all the headers and the exact bytes of the response.

<!-- example: source bindings/ruby/examples/driver/inspect_rest.rb -->
