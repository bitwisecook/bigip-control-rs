# BIG-IP Tcl binding

[Manual index](../README.md) · [API and driver coverage](coverage.md) · [Tcl manpage source](../tcl/bigip.man)

Requires Tcl 9.0 or later, Tcllib, and `bigip-control-bridge` on `PATH`.
Add the directory containing `pkgIndex.tcl` to `auto_path`. Package 2.0 uses TclOO
client methods in place of the 1.0 namespace procedures.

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
command name. Call `destroy` when done. A client owns its default bridge.
An adaptor borrows its driver. To specify a bridge executable or share a
bridge across clients, pass it to the constructor. The caller owns a
supplied bridge.

```tcl
set bridge [::bigip::Bridge new /opt/bigip/bin/bigip-control-bridge]
set estate [::bigip::Estate new $bridge]
set application [::bigip::Application new $bridge]
# Use the clients here, then destroy them before the bridge.
```

`$bridge invoke request` accepts one JSON protocol request and returns its
JSON response. This is useful for sending an existing JSON document without
decoding and re-encoding it. Typed clients handle the envelope for you.
