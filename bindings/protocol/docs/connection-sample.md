# Sample a connection table

Send `connection_sample` on a REST driver, with an integer `listener_port`. The response contains the `device` that answered, and a `table`.
The table has its `query`, its `connections` and an API `warning` if there is one.

If the driver refuses the read, the operation returns a typed error. It also
returns an error if the identity of the appliance changes during the read.
The response must echo the requested listener filter on the verified
management origin. Partial or unrecognised response framing returns an
error, including when the reply contains no rows.

Each row gives the endpoints of the client, the listener, the source on the
appliance and the origin. An endpoint has an IP address, and can have a route
domain and a port. The source and the origin can be absent.

A row has one set of counters for each leg, from the point of view of the
appliance. Each counter is a decimal string in the response, and a native integer
in the language packages. A missing counter is not the same as zero.

[Rust](../../../crates/control/docs/index.md#sample-a-connection-table) ·
[Python](../../python/docs/index.md#sample-a-connection-table) ·
[Go](../../go/docs/index.md#sample-a-connection-table) ·
[Tcl](../../tcl/docs/index.md#sample-a-connection-table) ·
[Ruby](../../ruby/docs/index.md#sample-a-connection-table) ·
[JavaScript](../../js/README.md#sample-a-connection-table) ·
[TypeScript](../../js/typescript.md#sample-a-connection-table) ·
[C](../../c/docs/index.md#sample-a-connection-table) ·
[C++](../../cpp/docs/index.md#sample-a-connection-table) ·
[Java](../../java/docs/index.md#sample-a-connection-table)
