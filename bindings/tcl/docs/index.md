# BIG-IP Tcl binding

[Read-only archive drivers](../../../reference/tcl/archive/index.html)

[Manual index](../../README.md) · [API and driver coverage](../../coverage.md) · [TclOO reference](../bigip.man)

Install the native Tcl package and Tcllib, then add the package directory
to `auto_path`. Tcl 9.0 is the default. The package also supports Tcl 8.6
and 9.1. On Linux or macOS, `make tcl` builds an unpacked package in
`dist/tcl` using the available Tcl SDKs.

The package loads a C extension for the interpreter's Tcl stubs ABI.
TclOO objects call the Rust library in-process and synchronously.
[Build and install](../../../docs/build-wrappers.md#build-the-native-tcl-package)

## Read a pool monitor policy

Run `tclsh bindings/tcl/examples/monitor_policy.tcl dist/tcl fixtures/checkout.scf`
from the checkout. Supply a quoted tmsh monitor expression as a third
argument to inspect your own policy.

<!-- example: source bindings/tcl/examples/monitor_policy.tcl -->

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

With a managed handle you can read properties, follow references, or
obtain a typed observation. Ordered collections use Tcl lists of handles.
A constructor accepts Tcl dictionaries, including other TclOO records
as values. A rejected request raises a Tcl error with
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

Create clients with `new`, or use `create name` to give the object a Tcl
command name. Call `destroy` when done. A client owns its default native connection.
An adaptor borrows its driver. To share a connection across clients, pass a `Bridge` instance to the
constructor. The caller owns a supplied instance. `Bridge new` uses the
native extension. Pass an executable explicitly to use the standalone
JSON bridge.

<!-- example: source bindings/tcl/examples/plan.tcl -->

[Download this script](../examples/plan.tcl).

`$bridge invoke request` accepts one JSON protocol request and returns its
JSON response. Use it with an existing JSON protocol document. Typed
clients dispatch directly and handle structured errors for you.

## Read a topology snapshot

Install the native package and Tcllib. This complete TclOO example reads
LTM and BIG-IP DNS objects from an SCF, UCS or QKView using the format you
select. The sample objects live under `/Tenant/App`.

```sh
tclsh bindings/tcl/examples/archive.tcl scf fixtures/archive-objects.scf
```

Pass the format, snapshot path, and optionally a partition and folder.

<!-- example: source bindings/tcl/examples/archive.tcl -->

## Preview a REST request target

Install the native package and add its directory to `auto_path`. Run
`tclsh bindings/tcl/examples/rest_target.tcl` to print the encoded target
for a pool member. Pass an optional qualified pool name as the first argument.

<!-- example: source bindings/tcl/examples/rest_target.tcl -->

## Sample a connection table

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. With the native
package on `auto_path`, run `tclsh sample_connections.tcl 19960` with
your listener port. Follow the sample to the verified device and its table,
then follow each row to its endpoints and leg counters.

<!-- example: source bindings/tcl/examples/sample_connections.tcl -->

[TclOO API reference](../../../tcl-api/Adaptor.html#sample_connections)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. With the native
package on `auto_path`, run `tclsh pool_members.tcl /Common/backend`.
The pool returns a list of TclOO member handles after verifying the collection.
Each handle carries its configured name and any resolvable endpoint.

Pass `--with-monitor` to call `$pool read_configuration`. The TclOO result
provides `revision`, `members` and `monitor_policy`. A pool change during
paging raises `BIGIP projection_unavailable`.

<!-- example: source bindings/tcl/examples/pool_members.tcl -->

[TclOO API reference](../../../tcl-api/Pool.html#members)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`, then run
`tclsh monitor_timing.tcl /Common/tcp-check`. The monitor returns
a TclOO timing object with the interval, timeout and revision.

<!-- example: source bindings/tcl/examples/monitor_timing.tcl -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run
`tclsh virtual_configuration.tcl /Common/frontend`.
The managed read returns the listener, optional pool and ordered iRule links
with a single revision. The REST driver requires all three fields to be
present. An explicit empty iRule list and an unset pool are valid results.

Run `tclsh virtual_configuration.tcl /Common/frontend --tmsh` to read through tmsh over HTTPS.

<!-- example: source bindings/tcl/examples/virtual_configuration.tcl -->
