# Tcl libraries and transports

[Tcl API reference](index.md)

| Function | Library |
| --- | --- |
| JSON | Use `json` and `json::write` from Tcllib for JSON files. Native TclOO methods use Tcl values directly. |
| IP and CIDR | The `ip` package from Tcllib normalises addresses and calculates prefixes. The TclOO [address and network types](values.md) add BIG-IP route domains and format endpoints. |
| HTTP(S) in Tcl applications | Tcl includes `http`. TclTLS adds a TLS socket for HTTPS. Use them for application health checks. BIG-IP management calls use the shared Rust transport, which classifies responses and compares the device identity. |
| SSH in Tcl applications | Call OpenSSH with `exec` and an argument list. For BIG-IP, the `TmshDriver` uses the shared Rust transport, which compares host keys. |

[Tcllib JSON](https://core.tcl-lang.org/tcllib/doc/trunk/embedded/md/tcllib/files/modules/json/json.md) · [Tcl HTTP](https://www.tcl-lang.org/man/tcl9.0/TclCmd/http.html) · [TclTLS](https://core.tcl-lang.org/tcltls/) · [OpenSSH](https://www.openssh.org/manual.html)


## Project a running REST collection

Use a native REST driver with a kind, partition and row budget.

```tcl
set inventory [$driver inventory site ltm/monitor/http Common -fields {interval} -page_size 100 -max_rows 1000]
foreach row [$inventory observations] {
    set interval [dict get [$row fields] interval]
    if {[$interval state] eq "known"} {
        puts [list [[$row key] name] [$row revision] [[$interval value] value]]
    }
}
```

The driver owns the returned TclOO inventory and its records. It reports
the member, version, build and capture time in Unix epoch milliseconds.
Use the projected rows for discovery and load fresh adaptor evidence for
checked changes.
