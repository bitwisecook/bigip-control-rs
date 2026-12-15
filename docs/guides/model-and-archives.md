# Typed model, graph and archives

[Stack manual](README.md) · [Archive API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/archive/index.html) · [Python graph API](../../bindings/python/docs/graph.md)

The registry describes object kinds, properties and reference roles.
`bigip-conf-tree` owns the configuration parser, typed values and graph. Managed
reads project the fields required by a caller. Query, report, editor and
archive consumers can use the shared configuration model and references.

## Values and identities

| Concept | Use |
| --- | --- |
| Qualified name | Preserve partition and folder segments. `/Common/App/vs` and `/Tenant/App/vs` name different objects. |
| Endpoint | Address, optional route domain and optional port are separate. IPv4 can use colon ports, and IPv6 can use the native dot-port or a bracketed spelling. Preserve explicit zero, wildcard spelling and omitted fields. |
| Reference | Keep the source object, source property and recorded spelling. A linked pool view may contain no resolved target. |
| Identity | The managed `ObjectId` is authority, partition, kind and qualified path. It identifies plan operations. The registry design's generated rename-stable object identity is a separate concern from this API. |
| Dialect | Object kind, field, reference type, value constraints and native mutation spelling must be interpreted for the target version and driver. Registry coverage and appliance write qualification answer different questions. |

The expanded [registry contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-registry-architecture.md#typed-values)
describes kinds, versioning, relationship edges, source ranges and the graph
identity design.

## Archive formats and provenance

SCF supplies configuration text. UCS supplies recognised configuration
members and can require a passphrase. The QKView reader accepts supported
gzip-tar layouts and projects configuration members, including partition
configuration. The reader records the file digest and member names.
Unsupported archive layouts, missing objects, duplicated identities and
unavailable projections require a complete current projection before choosing a write.
Archive coverage here is configuration. Logs, statistics and capture
durations have separate inputs.

[Python example](../../bindings/python/docs/stack-examples.md#typed-model-graph-and-archives)

Use `Graph.from_archive(path, format="ucs", authority="east")` to load a
file-backed view with archive provenance. `VirtualServer.pool` raises
`UnresolvedReferenceError` when the configured default cannot be resolved.
Use `Graph.pool_link` to keep the unresolved relationship available for
diagnosis. `Graph.pools` returns distinct resolved pools across supported
relationships. [Pool links](../../bindings/python/docs/pool-link.md) · [Endpoint](../../bindings/python/docs/endpoint.md)

## Query, reporting and source fidelity

The CLI's query engine and report generator consume structured
configuration and relationship data. The editor can use source-aware
spans for object and reference navigation. The graph derived from an
archive identifies what was captured. It does not certify a live appliance's
state, synchronisation or certificate validity at a later time.
[Query internals](https://github.com/bitwisecook/f5q-rs/blob/main/docs/design/f5/f5-query-engine-internals.md) · [Report renderer](https://github.com/bitwisecook/f5q-rs/blob/main/docs/design/f5/f5-query-renderer-contract.md)
