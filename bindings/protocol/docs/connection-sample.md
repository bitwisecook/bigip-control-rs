# Sample a connection table

Send `connection_sample` with a native REST `driver` and an integer
`listener_port`. The response contains the verified `device` and a `table`
with its `query`, `connections` and optional API `warning`. The same
operation returns a typed error if the driver denies the read or the local
appliance identity changes during sampling.

Each row names the client, listener, appliance-side source and origin
endpoints. Endpoints carry an IP address, optional route domain and optional
port. Either origin-side endpoint may be absent. The two counter sets are
relative to the appliance. Counter values are decimal strings in the wire
response and native integers in the SDKs. Missing counters remain distinct
from zero.

[Rust](../../../crates/bigip-control/docs/index.md#sample-a-connection-table) ·
[Python](../../python/docs/index.md#sample-a-connection-table) ·
[Go](../../go/docs/index.md#sample-a-connection-table) ·
[Tcl](../../tcl/docs/index.md#sample-a-connection-table) ·
[Ruby](../../ruby/docs/index.md#sample-a-connection-table) ·
[JavaScript](../../js/README.md#sample-a-connection-table) ·
[TypeScript](../../js/typescript.md#sample-a-connection-table) ·
[C](../../c/docs/index.md#sample-a-connection-table) ·
[C++](../../cpp/docs/index.md#sample-a-connection-table) ·
[Java](../../java/docs/index.md#sample-a-connection-table)
