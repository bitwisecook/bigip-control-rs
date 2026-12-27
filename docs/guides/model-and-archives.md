# Typed model and archives

[Stack manual](README.md) · [Archive API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/archive/index.html) · [Python archive driver](../../bindings/python/docs/reference/adaptor/archive.md)

The registry describes object kinds, properties and reference roles.
`bigip-conf-tree` owns the configuration parser, the typed values and the
graph. Managed reads give only the fields that a caller must have. Queries,
reports, the editor and archive readers can use the same configuration model
and references.

## Use an archive as starting evidence

Select an archive that contains the required folders and parts. Load the objects and track missing fields. Use the resulting [observation coverage](../glossary.rst#term-Observation-coverage) to decide whether you can plan a change.

<a id="guide-model-and-archives-flow-diagram"></a>

<!-- diagram: linked observation-flow -->

![The saved archive supplies an explicit load. The view and a draft can feed a preview.](observation-flow.svg)

[Object model](../design/object-model.md) · [Python archive workflow](../../bindings/python/docs/reference/adaptor/archive.md) · [Diagram source](observation-flow.dot)

<a id="guide-model-and-archives-flow-example"></a>

Run the Python example with the binding installed. Check the printed listener address and default pool name.

```bash
python bindings/python/examples/adaptor/observe.py /Common/checkout --scf fixtures/checkout.scf
```

## Values and identities

| Concept | Use |
| --- | --- |
| Qualified name | Keep the partition and folder segments. `/Common/App/vs` and `/Tenant/App/vs` name different objects. |
| Endpoint | The address, the optional route domain and the optional port are separate. IPv4 can use colon ports. IPv6 can use the native dot-port or a bracketed spelling. Keep an explicit zero, the wildcard spelling and omitted fields. |
| Reference | Keep the source object, the source property and the recorded spelling. The view of a linked pool can contain no resolved target. |
| Identity | The managed `ObjectId` is the authority, partition, kind and qualified path. It identifies plan operations. It is not a generated object identity that stays the same after a rename. |
| Dialect | Interpret the object kind, field, reference type, value limits and native write spelling for the target version and driver. Registry coverage does not show that a write to a device is qualified. |

The full
[registry contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-registry-architecture.md#typed-values)
describes kinds, versions, relationship edges, source ranges and the identity
design of the graph.

## Archive formats and provenance

| Format | What the reader uses |
| --- | --- |
| SCF | Configuration text |
| UCS | Recognised configuration members. A UCS can have a passphrase. |
| QKView | Configuration members in supported gzip-tar layouts, which include the partition configuration |

The reader records the file digest and the member names. An unsupported
layout, a missing object, a duplicate identity or an unavailable projection
makes the archive incomplete. In these cases, get a complete current
projection before you select a write.

A reference is a full path, such as `/Common/web`. If an archive or tmsh gives
a name without its folder, the reader uses the folder of that text. A REST
reply does not show the folder, so a typed read of such a reference gives
`bigip.view.not-loaded`, and the observation keeps the text. Some objects are in
no partition, so their full name is a bare name, such as `1.1`. These are the
interfaces, trunks, users, partitions, management addresses, database variables,
services, software images, software volumes and logical disks.

A provisioned module is also in no partition, so the name of a `sys/provision`
object is `ltm`, and not `/ltm` or `/Common/ltm`. For a read, a change or
`device.key`, the old form `/ltm` names the same module, because a stored run
can hold it. A name with a partition gives `bigip.key.invalid`. A view that you
loaded by kind has only the bare name.

A QKView can leave data out, so a field that it does not state is unread, and
not unset. A field with a catalogue default still gives that default. In an SCF
or a UCS, a missing field is unset. Without a stated format, the reader takes a
gzip-tar file with no UCS version file as a QKView.

A DNS pool or a wide IP can have the same name for two record types. An estate
plan selects one of them with `record_type` in the desired state. A read that
does not give the record type gives an unknown observation.

Archive coverage here means configuration. Logs, statistics and capture
durations have separate inputs.

[Python example](../../bindings/python/docs/stack-examples.md#typed-views-of-a-snapshot)

In Python, load the archive through a device, and build the typed view with
`View.from_observations`. A link to an object that the view does not contain keeps its
path and has a `reason`.

### Pool entry settings on an HTTPS or SVCB Wide IP

A ratio on a Wide IP's pool entry belongs to that Wide IP. The same pool
can have a different ratio in another Wide IP.

In a REST fixture, an inline pool entry with its identity and ratio supplies
a typed child in the view. The SCF fixture keeps the pool names but omits
the typed entry settings. Check the names and the source before treating
an empty typed pool mapping as absence.

The custom observation source rejects the same nested entry with
`bigip.observation.invalid` in the fixture. The underlying [registry](../../catalogue/types/gtm.toml)
describes the parent field as a list of links, and the REST adaptor projects
the entry settings into child observations.

## Queries, reports and source positions

The query engine and report generator of the CLI use structured configuration
and relationship data. The editor can use source spans to go to objects and
references.

The view of an archive identifies the captured data. It does not prove the
state, the synchronisation or the certificate validity of a live device at a
later time.
[Query internals](https://github.com/bitwisecook/f5q-rs/blob/main/docs/design/f5/f5-query-engine-internals.md)
·
[Report renderer](https://github.com/bitwisecook/f5q-rs/blob/main/docs/design/f5/f5-query-renderer-contract.md)
