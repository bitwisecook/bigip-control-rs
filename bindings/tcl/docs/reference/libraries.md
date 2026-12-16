# Tcl libraries and transports

[Tcl API reference](index.md)

| Function | Library |
| --- | --- |
| JSON | Use `json` and `json::write` from Tcllib for JSON files. The optional subprocess bridge also uses them. Native TclOO methods use Tcl values directly. |
| IP and CIDR | The `ip` package from Tcllib normalises addresses and calculates prefixes. The TclOO [address and network types](values.md) add BIG-IP route domains and format endpoints. |
| HTTP(S) in Tcl applications | Tcl includes `http`. TclTLS adds a TLS socket for HTTPS. Use them for application health checks. BIG-IP management calls use the shared Rust transport, which classifies responses and compares the device identity. |
| SSH in Tcl applications | Call OpenSSH with `exec` and an argument list. For BIG-IP, the Tcl `TMSH` driver uses the shared Rust transport, which compares host keys. |

[Tcllib JSON](https://core.tcl-lang.org/tcllib/doc/trunk/embedded/md/tcllib/files/modules/json/json.md) · [Tcl HTTP](https://www.tcl-lang.org/man/tcl9.0/TclCmd/http.html) · [TclTLS](https://core.tcl-lang.org/tcltls/) · [OpenSSH](https://www.openssh.org/manual.html)
