# BIG-IP Tcl binding

[Read-only archive drivers](../../../reference/tcl/archive/index.html)

[Manual index](../../README.md) · [API and driver coverage](../../coverage.md) · [TclOO reference](../bigip.man)

Install the native Tcl package and Tcllib. Then add the package directory to
`auto_path`. Tcl 9.0 is the default. The package also supports Tcl 8.6 and 9.1.
On Linux or macOS, `make tcl` builds the package in `dist/tcl` with the Tcl SDKs
that it finds.

The package loads a C extension for the stubs ABI of the interpreter.
TclOO objects call the Rust library in the same process and wait for the result.
[Build and install](../../../docs/build-bindings.md#build-the-native-tcl-package)

## Open an adaptor and change a device

`::bigip::Adaptor open` takes a driver, or a list of drivers in order, for each authority.
A driver goes over a connection: `::bigip::Connection https`, `ssh`, `shell_over_rest`,
`asm_shell`, `file`, `bytes`, `fixture` or `exchange`. A connection holds no password: at
each login the driver asks the `credentials` command of the providers. `$adaptor device`
gives a device. `$device load` gives a
view, which is a typed dictionary. `$device transaction` gives a transaction, and
`$tx commit` gives the outcome of its durable run. Each wait takes `-timeout ms`, and an
error has `-errorcode {BIGIP TYPE code fields}`.

```tcl
proc password_of {authority account} {return $::env(BIGIP_PASSWORD)}
set https [::bigip::Connection https bigip.example:443 admin]
set driver [::bigip::RestDriver new $https]
set adaptor [::bigip::Adaptor open [dict create east-a $driver] \
    -providers [dict create credentials password_of]]
try {
    set device [$adaptor device east-a]
    set pool [$device key ltm/pool /Common/checkout]
    set tx [$device transaction -request-id change-1]
    $tx set $pool {members /Common/web1:80 ratio} 5
    set outcome [$tx commit]
} finally {
    $adaptor destroy
}
```

[Front door reference](reference/adaptor/adaptor.md)

## Read and change typed objects

Each kind of the catalogue has an ensemble under `::bigip::model::<module>`,
such as `::bigip::model::ltm::Pool`, that reads an observation of a view. A
kind that the library can manage also has an edit ensemble, such as
`::bigip::model::ltm::PoolEdit`. A module loads on the first use of one of its
commands. The [manual](../bigip.man) has each command form.

```tcl
set Pool ::bigip::model::ltm::Pool
set observation [dict get [$device load -keys [list $key]] objects $key]
puts [$Pool load_balancing_mode $observation]
dict for {name member} [$Pool members $observation] {
    puts "$name [::bigip::model::ltm::PoolMembers ratio $member]"
}
set tx [$device transaction]
::bigip::model::ltm::PoolEdit description $tx $key checkout
::bigip::model::ltm::PoolEdit members $tx $key /Common/web1:80 ratio 5
::bigip::model::ltm::PoolEdit clear_description $tx $key
```

A field that is not set or is null gives an empty string. A field that the
load did not read causes the error `BIGIP INVALID bigip.view.not-loaded`, so
an absent value never looks empty. A field that the device sets has no edit.
The [test](../tests/model/test-kinds.tcl) uses the pool and its members with
the fixture device. After a change of the catalogue,
`bigip-control-generate tcl bindings/tcl/model` writes the data files again.

## Read a pool monitor policy

From the repository root, run
`tclsh bindings/tcl/examples/adaptor/monitor_policy.tcl dist/tcl fixtures/checkout.scf`.
To use your own policy, pass a quoted tmsh monitor expression as the third
argument.

<!-- example: source bindings/tcl/examples/adaptor/monitor_policy.tcl -->

```tcl
package require bigip::binding 2.0

if {$argc != 2} {error {usage: tclsh objects.tcl SNAPSHOT.scf /PARTITION/FOLDER/VIRTUAL}}
lassign $argv snapshot path
set source [::bigip::SCF new $snapshot]
set appliance [::bigip::Adaptor new $source]
try {
    set virtual [$appliance virtual_server $path]
    set destination [$virtual destination]
    puts [list [[$virtual partition] name] [[$virtual folder] path] \
        [$destination ip] [$destination route_domain] [$destination port]]
    set pool [$virtual pool]
    if {$pool ne {}} {
        foreach endpoint [$pool destinations] {
            puts [list [$endpoint address] [$endpoint route_domain] [$endpoint port]]
        }
    }
} finally {
    $appliance destroy
    $source destroy
}
```

A managed handle reads properties, follows references and returns typed
observations. An ordered collection is a Tcl list of handles. A constructor
accepts a Tcl dictionary, which can contain other TclOO records as values. If
the library rejects a request, the method causes a Tcl error with
`-errorcode {BIGIP code}`.

## Reference manuals

- [iControl REST routes and methods](../../../reference/tcl/rest/index.html)
- [tmsh commands and topics](../../../reference/tcl/tmsh/index.html)
- [Managed BIG-IP objects](../../../reference/tcl/objects/index.html)
- [Adaptor and drivers](reference/adaptor/index.md)
- [IP addresses and networks](reference/values.md)
- [Estate previews and transactions](reference/estate/index.md)
- [Application releases](reference/application/index.md)
- [Tcl libraries and transports](reference/libraries.md)
- [Profiler methods](reference/profiler.md)
- [Preview and rehearse an estate](reference/estate-deployment.md)

## Object ownership and bridge

Create a client with `new`. To give the object a Tcl command name, use
`create name`. Call `destroy` when you do not use the object again.

A client owns its default `Bridge`, and an adaptor borrows its driver. A `Bridge`
selects how the operations run. `Bridge new` uses the native extension. To use
the standalone JSON bridge, pass the path of its executable. Many clients can
share one `Bridge`, and the caller then owns it. A `Bridge` is not a connection:
each read connects to the device and authenticates again.

<!-- example: source bindings/tcl/examples/estate/plan.tcl -->

[Download this script](../examples/estate/plan.tcl).

`$bridge invoke request` accepts one JSON protocol request and returns its JSON
response. Use it if you already have a JSON protocol document. The typed clients
send requests directly and change each rejection into a Tcl error.

## Read a topology snapshot

Install the native package and Tcllib. This TclOO example reads LTM and BIG-IP
DNS objects from an SCF, UCS or QKView in the format that you select. The sample
objects are in `/Tenant/App`.

```sh
tclsh bindings/tcl/examples/adaptor/archive.tcl scf fixtures/archive-objects.scf
```

Pass the format and the snapshot path. You can also pass a partition and folder.

<!-- example: source bindings/tcl/examples/adaptor/archive.tcl -->

## Preview a REST request target

Install the native package and add its directory to `auto_path`. To print the
encoded target for a pool member, run
`tclsh bindings/tcl/examples/driver/rest_target.tcl`. You can pass a qualified pool
name as the first argument.

<!-- example: source bindings/tcl/examples/driver/rest_target.tcl -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Add the native
package to `auto_path`. Then run `tclsh sample_connections.tcl 19960` with your
listener port.

The sample has the device identity and the connection table. The adaptor
compares the device identity before and after the read. Each row of the table
has its endpoints and the counters for each leg.

<!-- example: source bindings/tcl/examples/profile/sample_connections.tcl -->

[TclOO API reference](../../../tcl-api/Adaptor.html#sample_connections)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Add the native
package to `auto_path`. Then run `tclsh declared.tcl /Common/shop`.

The properties of an object are typed values, as in a desired configuration. The
`plan_declared` method of an `Application` opens no connection. An empty
declaration plans a creation or a deletion. A write is possible only on BIG-IP 21.1.0.4, build 0.0.3.
On each other build, `--apply` causes the error code `BIGIP deployment_blocked` and sends nothing.

`compare_declared` compares a declaration with a saved response. `rehearse_declared`
runs a plan on a device in memory. The third element of the error code is a
dictionary with the `reason` or the `outcome`.

<!-- example: source bindings/tcl/examples/driver/declared.tcl -->

[TclOO API reference](../../../tcl-api/Adaptor.html#check_declared) · [Rules and limits](../../protocol/docs/declared.md)

## Use secrets

Give the driver a resolver. The adaptor and everything above it have only a
`SecretToken`, and the driver gets the value immediately before it sends the change.
The example writes a password to a monitor, and makes sure that the device encrypted it.
`write_secret` is deprecated and goes in the next minor version: in a transaction, use
`$tx secret key path token`, with the resolver in the providers of
[`Adaptor open`](reference/adaptor/adaptor.md).

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SECRETS_DIRECTORY`. Add the
native package to `auto_path`. Then run
`tclsh write_secret.tcl "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/tcl/examples/secret/write_secret.tcl -->

A resolver is a command prefix. The driver adds a lookup, which is a dictionary, and the
command returns the value as text. An empty string is also a value. Thus a command that
does not have the secret must throw `{BIGIP SECRET not_found}`. This one reads Vault:

```tcl
package require http
package require json

proc vault_secret {address token lookup} {
    lassign [split [dict get $lookup location] #] path field
    set version [expr {[dict get $lookup version] eq {} ? 0 : [dict get $lookup version]}]
    set answer [::http::geturl $address/v1/[regsub / $path /data/]?version=$version \
        -headers [list X-Vault-Token $token] -timeout 5000]
    try {
        set status [::http::ncode $answer]
        set body [encoding convertfrom utf-8 [::http::data $answer]]
    } finally {
        ::http::cleanup $answer
    }
    if {$status ni {200 404}} {error "Vault cannot answer: $status"}
    set found [::json::json2dict $body]
    if {![dict exists $found data data $field]} {
        throw {BIGIP SECRET not_found} "Vault does not have the secret"
    }
    return [dict get $found data data $field]
}

set secrets [list vault_secret https://vault.shop.example:8200 $token]
set driver [::bigip::IControlRest new $options -secrets $secrets]
```

For HTTPS, also register a TLS socket with `::http::register`.

`EnvSecretResolver`, `DotEnvSecretResolver`, `KeyValueSecretResolver`,
`ArgumentSecretResolver` and `ChainSecretResolver` are commands that return such a
prefix. `TMSH` with the transport `ssh` also has the option `-secrets`.

An agent that serves more than one application also has a map of names and
permissions. `SecretAgent` takes a dictionary with a resolver for each kind of source in
the map, and `for_application` gives the resolver for a driver. The next example makes
sure that an agent can supply the secrets of a plan. It shows the size of each value, or
the reason for a refusal.

Run `tclsh secrets.tcl agent.toml manifest.json`.

<!-- example: source bindings/tcl/examples/secret/secrets.tcl -->

The `with` method puts a `SecretValue` in a variable, runs a script, and destroys the
value. A failure has the error code `BIGIP SECRET` and then the reason. The error of a
resolver can contain a value, so the library does not give it to you. Tcl cannot overwrite
the memory of a value.

TclOO API reference: [resolvers](../../../tcl-api/index.html),
[write_secret](../../../tcl-api/Adaptor.html#write_secret) and
[SecretAgent](../../../tcl-api/SecretAgent.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Add the native package to `auto_path`. Then run
`tclsh tmsh_change.tcl /Common/web "Web service"`.

<!-- example: source bindings/tcl/examples/driver/tmsh_change.tcl -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- The arguments are pairs of a kind and a value. The kind `word` is one name, option or
  value, and `words` is a list of them. The kind `block` is a list or a group of settings,
  and its value has pairs also. The kind `secret` is a `SecretToken`, and only SSH accepts
  it.
- `tmsh_transaction` sends commands together or not at all, `tmsh_merge` sends configuration
  text such as an iRule, and `tmsh_edit` gives the text of one object to a command prefix.
- A failed change has the error code `BIGIP TMSH` and then the delivery, which tells how far
  the change came.

[TclOO API reference](../../../tcl-api/Adaptor.html#tmsh_run) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write an exchange in Tcl

To send iControl REST requests with your own HTTP client, give a command prefix to
`::bigip::Exchange`. For an adaptor, give the exchange to `::bigip::Connection exchange`,
and the connection to `::bigip::RestDriver`. The exchange gives the command a request, which
is a dictionary, and the command returns the answer as a dictionary. The library makes the requests, checks the answers and puts
the value of each secret in the request.

The example uses the program `curl`. It reads a pool and writes a password to a monitor.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SHOP_CHECKOUT_PROBE`. Run
`tclsh driver.tcl /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/tcl/examples/transport/driver.tcl -->

- The request has the fields `method`, `target`, `headers` and `body`. The answer has the
  fields `status`, `headers` and `body`. The headers are a list of names and values, as for
  the package `http`. The two bodies are bytes.
- Send each request one time, with a time limit, and do not follow a redirect.
- If the command causes an error, the library reports that the result is not known. The
  text of that error is not in the message. Use the method `failure` of the exchange to get
  it.
- Do not log the body of a request or the result of `failure`, because they can contain a
  secret.
- The exchange needs the native package, and does not work with a bridge program. Its command
  cannot use `yield`.
- `apply_declared` and the methods of an estate need a driver of the library.

TclOO API reference: [Exchange](../../../tcl-api/Exchange.html) · [Connection](../../../tcl-api/Connection.html) · [RestDriver](../../../tcl-api/RestDriver.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Add the native
package to `auto_path`. Then run `tclsh pool_members.tcl /Common/backend`.

The adaptor makes sure that the collection is complete. Then the pool returns a
list of TclOO member handles. Each handle has its configured name, and its
endpoint if the address is resolved.

To call `$pool read_configuration`, pass `--with-monitor`. The TclOO result has
`revision`, `members` and `monitor_policy`. If the pool changes during the read,
the method causes the error `BIGIP projection_unavailable`.

<!-- example: source bindings/tcl/examples/adaptor/pool_members.tcl -->

[TclOO API reference](../../../tcl-api/Pool.html#members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh monitor_timing.tcl /Common/tcp-check`. The monitor returns a TclOO timing
object with the interval and timeout in seconds, and the revision.

<!-- example: source bindings/tcl/examples/adaptor/monitor_timing.tcl -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh virtual_configuration.tcl /Common/frontend`.

The read returns the listener, the optional pool and the ordered iRule links
with one revision. An empty iRule list and an unset pool are valid results.

To read through tmsh over HTTPS, run
`tclsh virtual_configuration.tcl /Common/frontend --tmsh`.

<!-- example: source bindings/tcl/examples/adaptor/virtual_configuration.tcl -->
