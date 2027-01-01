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

## Find a flow across both legs

The filtered lookup sends one connection-table request. Use
`RestSamples::lookup_connections` in Rust, `lookup_connections` in Python,
`bigip_driver_lookup_connections` in C, or `Driver::lookup_connections` in C++.
Specify address, port, or both for any combination of the client, listener,
translated source, and origin. Each returned row must satisfy every
selector. Select a positive row budget. An over-budget reply returns an
error without returning a partial table.

```python
from ipaddress import ip_address
from bigip_control.profile.connections import ConnectionEnd, EndpointMatch, lookup_connections

sample = lookup_connections(driver, {
    ConnectionEnd.CLIENT: EndpointMatch(ip=ip_address("192.0.2.80"), route_domain=7),
    ConnectionEnd.ORIGIN: EndpointMatch(port=8443),
}, max_rows=200, timeout=5)

for row in sample.connections:
    print(row.client, row.origin)
```

The sample keeps the physical member and build, the exact selector, the
caller's read-start time, and the device warning if present. An omitted
route-domain selector does not establish that the appliance searched every
domain. Results are attributed to the requested member and the scope of its
native query.

In C, pass an array of `bigip_connection_filter` values and a row budget.
Addresses use network byte order. A port-only filter uses address family 0.
The sample owns the returned metadata and rows. Release it with
`bigip_connection_lookup_sample_free`.

In C++, pass a `ConnectionLookup` with typed endpoint roles and optional
IPv4 or IPv6 addresses. The result owns its filters and rows. Catch
`bigip::integrity_error` when the response cannot prove the lookup scope.

```cpp
bigip::ConnectionLookup query{{
    {bigip::ConnectionEnd::client, bigip::IPv4Address{192, 0, 2, 80}, 7, std::nullopt},
    {bigip::ConnectionEnd::origin, std::nullopt, std::nullopt, 8443},
}, 200};
const auto sample = driver.lookup_connections(query);
```

In Swift, call `try await driver.lookupConnections(query)` with a
`ConnectionLookup`. The async API uses task cancellation. The native DocC
guide includes selectors and error handling.
[Swift DocC connection lookup](../../../swift-api/documentation/bigipadaptor/connectionlookups/index.html)

Java and Kotlin expose the same scoped reader through JNI.
[Java connection lookups](../../java/docs/index.md#look-up-connections-across-both-legs) ·
[Kotlin connection lookups](../../kotlin/docs/core-workflow.md#look-up-connections-across-both-legs)

Ruby and Tcl use the same in-process lookup. Ruby returns an owned sample with
`IPAddr` endpoints. Tcl returns a TclOO sample owned by the driver.
[Ruby connection lookups](../../ruby/docs/index.md#look-up-connections-across-both-legs) ·
[Tcl connection lookups](../../tcl/docs/index.md#look-up-connections-across-both-legs)

## Count scoped persistence records

A persistence count is a separate observation from a connection sample. For
a pool member, the native tmsh read scopes the count to the pool, node address
and node port. A diagnostic lookup can also select a client IP or a node IP.
The SDK retains the selector and any explicit route domain, verifies the
physical member and running build before and after the read, and records the
host read start time.

The SDK accepts the native summary only when its header, number of record
lines and terminal total agree and the captured text fits the 64 KiB limit.
A complete zero has no record lines. Missing, refused, oversized, or
incomplete evidence is an error. The SDK keeps the count and discards native
row content, which can include cookies or persistence tokens. A drain
decision still needs fresh connection and member-state evidence.

[Rust](../../../crates/control/docs/index.md#count-scoped-persistence-records) ·
[C](../../c/docs/index.md#count-scoped-persistence-records) ·
[Python](../../python/docs/api/index.rst#count-scoped-persistence-records) ·
[F5 tmsh persistence options](https://docs.f5.com/cli/tmsh-reference/16.0.0/modules/ltm/ltm_persistence_persist-records/)
