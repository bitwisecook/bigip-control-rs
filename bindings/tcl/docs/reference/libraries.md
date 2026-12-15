# Tcl libraries and transports

[Tcl API reference](index.md)

| Need | Library used or available |
| --- | --- |
| JSON | Tcllib's `json` and `json::write` are available for JSON files and for the optional subprocess bridge. Native TclOO methods use Tcl values directly. |
| IP and CIDR | Tcllib's `ip` package handles address normalisation and prefix arithmetic. The TclOO [address and network types](values.md) add BIG-IP route domains and endpoint formatting. |
| HTTP(S) in Tcl applications | Tcl ships `http`. TclTLS adds a TLS socket for HTTPS. These are useful for application health checks. BIG-IP management calls use the shared Rust transport, including its response classification and device identity checks. |
| SSH in Tcl applications | OpenSSH can be called with Tcl's `exec` and an argument list. For BIG-IP, the Tcl `TMSH` client uses the shared Rust carrier and its host-key handling. |

[Tcllib JSON](https://core.tcl-lang.org/tcllib/doc/trunk/embedded/md/tcllib/files/modules/json/json.md) · [Tcl HTTP](https://www.tcl-lang.org/man/tcl9.0/TclCmd/http.html) · [TclTLS](https://core.tcl-lang.org/tcltls/) · [OpenSSH](https://www.openssh.org/manual.html)
