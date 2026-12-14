# BIG-IP Tcl binding

[Manual index](../README.md) · [API and driver coverage](coverage.md) · [Tcl manpage source](../tcl/bigip.man)

Install the native Tcl package and Tcllib, then add the package directory
to `auto_path`. Tcl 9.0 is the default. The package also supports Tcl 8.6
and 9.1. On Linux or macOS, `make tcl` builds an unpacked package in
`dist/tcl` using the available Tcl SDKs.

The package loads a C extension for the interpreter's Tcl stubs ABI.
TclOO methods call the Rust library in-process and return Tcl dicts, lists
and scalars. Calls run synchronously in the calling Tcl interpreter.
[Build and install](../../docs/build-wrappers.md#build-the-native-tcl-package)

```tcl
package require bigip::binding 2.0

set source [::bigip::SCF new checkout.scf]
set appliance [::bigip::Adaptor new $source]
try {
    set vip {authority east partition Common kind virtual name /Common/checkout}
    set result [$appliance observe $vip {destination pool}]
    set observation [dict get $result observation]
    puts $observation
} finally {
    $appliance destroy
    $source destroy
}
```

Use the same adaptor with an iControl REST, tmsh, UCS or QKView driver.
Constructors take Tcl dictionaries or named archive paths. Methods return
ordinary Tcl dicts, lists and scalars. A rejected request raises a Tcl error
with `-errorcode {BIGIP code}`.

## Reference manuals

- [iControl REST routes and methods](tcl-reference/rest/index.html)
- [tmsh commands and topics](tcl-reference/tmsh/index.html)
- [Managed BIG-IP objects](tcl-reference/objects/index.html)
- [Adaptor and drivers](tcl-reference/adaptor/index.md)
- [IP addresses and networks](tcl-reference/values.md)
- [Estate previews and transactions](tcl-reference/estate/index.md)
- [Application releases](tcl-reference/application/index.md)
- [Tcl libraries and transports](tcl-reference/libraries.md)
- [Profiler methods](tcl-reference/profiler.md)
- [Preview and rehearse an estate](tcl-reference/estate-deployment.md)

## Object ownership and bridge

Create clients with `new`, or use `create name` to give the object a Tcl
command name. Call `destroy` when done. A client owns its default native connection.
An adaptor borrows its driver. To share a connection across clients, pass a `Bridge` instance to the
constructor. The caller owns a supplied instance. `Bridge new` uses the
native extension. Pass an executable explicitly to use the standalone
JSON bridge.

```tcl
set bridge [::bigip::Bridge new]
set estate [::bigip::Estate new $bridge]
set application [::bigip::Application new $bridge]
# Use the clients here, then destroy them before the bridge.
```

`$bridge invoke request` accepts one JSON protocol request and returns its
JSON response. Use it with an existing JSON protocol document. Typed
clients dispatch directly and handle structured errors for you.
