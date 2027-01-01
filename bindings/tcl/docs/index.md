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

## Getting Started

[Run the offline Tcl exercises](getting-started.md) to read saved TLS evidence,
recover a fixture commit and rehearse checkout publication.

## Open an adaptor and change a device

`::bigip::Adaptor open` takes a driver, or a list of drivers in order, for each authority.
A driver goes over a connection: `::bigip::Connection https`, `ssh`, `shell_over_rest`,
`asm_shell`, `file`, `bytes`, `fixture` or `exchange`. A connection holds no password: at
each login the driver asks the `credentials` command of the providers. `$adaptor device`
gives a device. `$device load` gives a
view with typed objects. `$device transaction` gives a transaction, and
`$tx commit` gives the outcome of its durable run. Each wait takes `-timeout ms`, and an
error has `-errorcode {BIGIP TYPE code fields}`.

```tcl
proc password_of {authority account} {return $::env(BIGIP_PASSWORD)}

# Connect to the device with iControl REST. The library asks for the password when it logs in.
set https [::bigip::Connection https bigip.example:443 admin]
set driver [::bigip::RestDriver new $https]
set adaptor [::bigip::Adaptor open [dict create east-a $driver] \
    -providers [dict create credentials password_of]]
try {
    # Load the pool. This step reads the device.
    set device [$adaptor device east-a]
    set view [$device load -keys [list [$device ref ltm::Pool /Common/checkout]]]
    set pool [$view get ltm::Pool /Common/checkout]

    # Draft a change of one member. This step does not write to the device.
    set tx [$device transaction -request-id change-1]
    [[$tx edit $pool] part members /Common/web1:80] configure -ratio 5

    # Commit the change. The device gets all of the transaction, or none of it.
    set outcome [$tx commit]
    puts "run [[$outcome run] id]: committed [$outcome committed]"
} finally {
    $adaptor destroy
}
```

[Front door reference](reference/adaptor/adaptor.md)

## Read and change typed objects

Each kind of the catalogue has a class in the namespace of its module, such as
`::bigip::model::ltm::Pool`. A view gives the objects, and an object has a method for each
field. A link gives the object at its end, so you can go from a virtual server to its
certificate. Where a command takes a class, `ltm::Pool` is enough.

```tcl
# Load the virtual servers, and follow the links to the certificates and the keys.
set view [$device load -kinds ltm::Virtual \
    -follow {profiles.cert_key_chain.cert profiles.cert_key_chain.key}]
set server [$view get ltm::Virtual /Shop/checkout]

# Read fields. The library parses the destination into an object.
puts "[[$server destination] address] [[$server destination] port]"

# Go from the client SSL profile to each certificate and its key.
foreach profile [$server profiles ltm::ProfileClientSsl] {
    foreach entry [dict values [$profile cert_key_chain]] {
        set certificate [$entry cert]
        puts "[$certificate name] [$certificate serial_number]"

        # Make sure that the certificate and the key match.
        puts [$certificate matches [$entry key]]
    }
}
```

The [certificate example](../examples/adaptor/certificate_path.tcl) is the full program. Run
`tclsh certificate_path.tcl backup.ucs /Shop/checkout`.

<!-- example: source bindings/tcl/examples/adaptor/certificate_path.tcl -->

- **Values.** A flag is 1 or 0, an integer is an integer, and a time is in seconds since 1970, as
  for `clock format`. An address, an endpoint and a network are objects with the method `text`,
  which gives the text of the device. A list is a Tcl list.
- **Words.** A field with a set of words gives the word. `$class words activation_modes` gives the
  words that the catalogue knows. A newer BIG-IP can have another word, and you get it as it is.
- **Links.** `$server default_pool` gives an object, and `$server rules` gives a list of objects.
  `$server names rules` gives the full paths, also for objects that the load did not read.
  `$server links rules` gives a dictionary for each link, with its `ref` and its `object`, or its
  `errorcode` and `message`. `$certificate used_by` gives the objects with a link to this one.
- **Parts.** `$pool members` gives a dictionary from the name of each member to its object.
  `$member parent` gives the pool.
- **No value.** A field, a link or an object that the device does not have is an empty string. A
  field, a link or a kind that the load did not read is the error
  `BIGIP INVALID bigip.view.not-loaded`. Thus an absent value never looks empty.
  `$pool field_state description` tells the two apart without an error.

To change objects, get an edit from a transaction. It has `configure`, as a Tk widget has:

```tcl
# Draft the changes of a pool. An option has the name of its field.
set tx [$device transaction]
set edit [$tx edit $pool]
$edit configure -description checkout -monitor [::bigip::model::at_least 1 /Common/http /Common/tcp]
$edit clear allow_nat

# Change one member, add another one, and remove a third one.
[$edit part members /Common/web1:80] configure -ratio 5
$edit add members /Common/web2:80 -ratio 1
$edit remove members /Common/web3:80

# Create a virtual server that uses the pool. A link takes an object or a full path.
$tx create ltm::Virtual /Common/checkout -destination 192.0.2.10:443 -default_pool $pool

# Send all the changes together.
$tx commit
```

A value that does not fit its field is an error before the library sends a request. A field that the
device sets has no option. The [manual](../bigip.man) has each command form, and the tests of the
[kinds](../tests/model/test-kinds.tcl), the [links](../tests/model/test-links.tcl) and the
[lists](../tests/model/test-lists.tcl) use them. After a change of the catalogue,
`bigip-control-generate tcl bindings/tcl/model` writes the data files again.

## Read a pool monitor policy

Run `tclsh bindings/tcl/examples/adaptor/monitor_policy.tcl`. It opens no connection. To use
your own policy, pass a quoted tmsh monitor expression as the argument.

<!-- example: source bindings/tcl/examples/adaptor/monitor_policy.tcl -->

## Reference manuals

[Handle errors and recover an admitted run](errors.md).

- [iControl REST routes and methods](../../../reference/tcl/rest/index.html)
- [tmsh commands and topics](../../../reference/tcl/tmsh/index.html)
- [Kinds of objects](../../../reference/tcl/objects/index.html)
- [Adaptor and drivers](reference/adaptor/index.md)
- [IP addresses and networks](reference/values.md)
- [Estate previews and transactions](reference/estate/index.md)
- [Application releases](reference/application/index.md)
- [Tcl libraries and transports](reference/libraries.md)
- [Profiler methods](reference/profiler.md)
- [Preview and rehearse an estate](reference/estate-deployment.md)

<a id="object-ownership-and-bridge"></a>

## Object ownership and the native client

Create a client with `new`. To give the object a Tcl command name, use
`create name`. Call `destroy` when you do not use the object again.

The typed clients use a `::bigip::Client` to run local operations in the
native extension. If you supply a client, you own it and can share it.
A driver copies its device connection, and an adaptor copies its drivers.

`::bigip::Bridge` is the former name. Its default constructor also uses the
native extension. Both class names reject an executable argument.

<!-- example: source bindings/tcl/examples/estate/plan.tcl -->

[Download this script](../examples/estate/plan.tcl).

`$client invoke request` accepts one JSON protocol request and returns its JSON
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

## Search a pinned inventory

Use typed criteria on an existing inventory snapshot. Every criterion must
match, and no search or page makes a device request.

```tcl
# Find the objects with almost this name, and with this address in route domain 42.
set scan [$snapshot search [list \
    [::bigip::inventory_name chekout -max_edits 1] \
    [::bigip::inventory_address 192.0.2.1 -field destination -route_domain 42]]]
try {
    # Show the first 50. The search uses the snapshot.
    set page [$scan page 50]
    puts [dict get $page rows]
} finally {
    $scan destroy
}
```

Use `inventory_field` for field comparisons, with an `inventory_value` for
exact typed equality. `$scan coverage` reports whether the source proved the
scope was complete, independently of `next` in the page.

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Add the native
package to `auto_path`. Then run `tclsh sample_connections.tcl 19960` with your
listener port.

The sample has the device identity and the connection table. The library
compares the device identity before and after the read. Each row of the table
has its endpoints and the counters for each leg.

<!-- example: source bindings/tcl/examples/profile/sample_connections.tcl -->

[TclOO API reference](../../../tcl-api/RestDriver.html#sample_connections)

## Look up connections across both legs

Give `lookup_connections` a dictionary of endpoint selectors and a positive
row budget. Each selector has an IP address, port, or both. Add
`route_domain` to an IP selector if the domain matters.

```tcl
set query {client {ip 192.0.2.80 route_domain 7} origin {port 8443}}
set sample [$driver lookup_connections $query 200 -providers $providers]
```

The sample owns the physical device identity, query, read time, rows and
warning. An out-of-scope reply raises a `BIGIP INTEGRITY` error.

[TclOO lookup reference](../../../tcl-api/RestDriver.html#lookup_connections)

## Count scoped persistence records

Call `$device persistence_count` through a protected tmsh driver. Select a
`client`, `node`, or exact `pool_member`. Keep the IP literal and optional
`route_domain` in the address dictionary.

```tcl
set query {by pool_member address {ip 2001:db8::1 route_domain 0} pool /Tenant/App/web port 8443}
set count [$device persistence_count $query -timeout 5000]
puts [dict get $count records]
```

The result dictionary contains `device`, `query`, `read_started_at`, and
`records`. An incomplete reply raises a `BIGIP INTEGRITY` error.

[TclOO persistence reference](../../../tcl-api/Device.html#persistence_count)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Add the native
package to `auto_path`. Then run `tclsh declared.tcl /Common/shop`.

The properties of an object are typed values, as in a desired configuration. The
`plan_declared` method of an `Application` opens no connection. An empty
declaration plans a creation or a deletion. Draft changes with the device's
`declared_workload` method. Use a durable journal, load the baseline and review
the preview before committing.

`compare_declared` compares a declaration with a saved response. `rehearse_declared`
runs a plan on a device in memory. The field `detail` of the error code is a
dictionary with the `reason` or the `outcome`.

<!-- example: source bindings/tcl/examples/driver/declared.tcl -->

[TclOO API reference](../../../tcl-api/RestDriver.html#check_declared) · [Rules and limits](../../protocol/docs/declared.md)

## Deploy an AS3 tenant or an application of FAST

The `as3_workload` method of a device plans one tenant of an AS3 declaration as a
transaction. AS3 owns the full partition of the tenant, and deletes each object
that is there and not in the declaration. Call `compare` before the preview: only
a comparison on the device shows what AS3 changes.

```tcl
# Make a transaction for the tenant. This step does not use the device.
set change [$device as3_workload $declaration Shop example-shop]

# Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
$change compare
foreach review [$change tenant_reviews] {
    foreach item [dict get $review changes] {
        puts "[dict get $item effect] [dict get $item key]"
    }
}
```

For FAST, `fast_render` renders a template, and `fast_workload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](../examples/adaptor/as3_tenant.tcl) has all the steps. The
[guide](../../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

`::bigip::document::parse` reads a document of an engine: `as3`, `onboarding` (DO), `fast`, `iapps`, `iapps_lx`
or `declarative_api`. Each block of the document is an object of its class, and each property is a method. No
call here uses a device.

```tcl
# Read the declaration, and show what does not follow the types of AS3.
set declaration [::bigip::document::parse as3 $json]
foreach finding [$declaration findings] {puts [dict get $finding text]}

# Find each HTTPS service, in all tenants and applications, and show the place of its pool.
foreach service [$declaration all as3::ServiceHttps] {
    set pool [$service pool]
    if {$pool ne {}} {puts "[[$service node] path] uses [$pool path]"}
}

# The declaration owns its blocks. Destroy it to free them all.
$declaration destroy
```

- A name is in snake case: `serverTLS` is `server_tls`.
- A property that is not there gives its default, or an empty string. `[$block node] given label` tells if the document gives it.
- A read of a value of a wrong type is an error with the code `BIGIP INVALID`, and a read of a link to nothing is an error with the code `BIGIP NOT-FOUND`.
- `[$block node]` has the place of a block: `path`, `name`, `parent`, `json` and `used_by`. `$tenant objects` is a dictionary of the objects with free names.
- A link can lead to a block, or to a `::bigip::document::DeviceLink`. `$link find $view` gives the object of the second in a view that you loaded.
- `$block object` of a DO document, and `$resource object` of a Declarative API document, is the native object that the block sets.
- `::bigip::document::parse as3 $json as3::Pool` reads one block that is not in a whole document.

[Example](../examples/document/as3_service.tcl)

## Use secrets

Open the adaptor with a secret resolver in its providers and set the field with
`$tx secret object field token`. The driver gets the value immediately before it sends the
change. The example commits a monitor password through a verified connection and accepts
the irreversible step when the previous value is unavailable. [Tcl adaptor](reference/adaptor/adaptor.md)

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SECRETS_DIRECTORY`. Add the
native package to `auto_path`. Then run
`tclsh write_secret.tcl ltm/monitor/http /Common/probe password checkout-probe`.

<!-- example: source bindings/tcl/examples/secret/write_secret.tcl -->

A resolver is a command prefix. The driver adds a lookup, which is a dictionary, and the
command returns the value as text. An empty string is also a value. Thus a command that
does not have the secret must throw `{BIGIP SECRET not_found}`. This one reads Vault:

```tcl
package require http
package require json

# Reads one field of a secret from Vault. The library calls this procedure only when it needs the
# secret.
proc vault_secret {address token lookup} {
    lassign [split [dict get $lookup location] #] path field
    set version [expr {[dict get $lookup version] eq {} ? 0 : [dict get $lookup version]}]
    # Ask for the version that the reference names, or for the newest one.
    set answer [::http::geturl $address/v1/[regsub / $path /data/]?version=$version \
        -headers [list X-Vault-Token $token] -timeout 5000]
    try {
        set status [::http::ncode $answer]
        set body [encoding convertfrom utf-8 [::http::data $answer]]
    } finally {
        ::http::cleanup $answer
    }
    # Vault gives 404 for a secret that is not there. Another status is a fault of Vault.
    if {$status ni {200 404}} {error "Vault cannot answer: $status"}
    set found [::json::json2dict $body]
    if {![dict exists $found data data $field]} {
        throw {BIGIP SECRET not_found} "Vault does not have the secret"
    }
    return [dict get $found data data $field]
}

# Give the procedure to the adaptor. The adaptor adds the lookup as the last argument.
set secrets [list vault_secret https://vault.shop.example:8200 $token]
set adaptor [::bigip::Adaptor open [dict create east $driver] \
    -providers [dict create secrets $secrets credentials password_of]]
```

For HTTPS, also register a TLS socket with `::http::register`.

`EnvSecretResolver`, `DotEnvSecretResolver`, `KeyValueSecretResolver`,
`ArgumentSecretResolver` and `ChainSecretResolver` are commands that return such a
prefix.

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
[transactions](../../../tcl-api/Transaction.html) and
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
- `$driver read` reads, and `$driver writer` gives a `TmshWriter` that changes. Its `transaction`
  sends commands together or not at all, `merge` sends configuration text such as an iRule, and
  `edit` gives the text of one object to a command prefix.
- In the error of a failed change, the field `delivery` tells how far the change came:
  `not-sent`, `answered` or `maybe-delivered`.

[TclOO API reference](../../../tcl-api/TmshWriter.html) · [Rules and limits](../../protocol/docs/tmsh.md)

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
- The command cannot use `yield`. The value of each header has only characters of ISO 8859-1.

TclOO API reference: [Exchange](../../../tcl-api/Exchange.html) · [Connection](../../../tcl-api/Connection.html) · [RestDriver](../../../tcl-api/RestDriver.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Add the native
package to `auto_path`. Then run `tclsh pool_members.tcl /Common/backend`.

One load reads the pool with its members. A member
without an address shows a dash. To read the monitor policy also, pass `--with-monitor`.

<!-- example: source bindings/tcl/examples/adaptor/pool_members.tcl -->

[TclOO API reference](../../../tcl-api/Device.html#load)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh monitor_timing.tcl /Common/tcp-check`. The script prints the interval and the timeout in
seconds, and the revision.

<!-- example: source bindings/tcl/examples/adaptor/monitor_timing.tcl -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh virtual_configuration.tcl /Common/frontend`.

The read returns the listener, the optional pool and the ordered iRule links
with one revision. An empty iRule list and an unset pool are valid results.

To read through tmsh over HTTPS, run
`tclsh virtual_configuration.tcl /Common/frontend --tmsh`.

<!-- example: source bindings/tcl/examples/adaptor/virtual_configuration.tcl -->
