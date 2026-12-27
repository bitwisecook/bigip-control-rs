# Search live traffic and run estate probes

Use this design for a support tool that follows traffic through an estate.
A [device](api/adapter.md) reads one BIG-IP member. An
[estate](estate-definition.md) selects the members and probe origins that
can answer the question. The support tool presents the results together
and keeps the source of each observation.

<a id="traffic-diagnostics-flow"></a>

<!-- diagram: linked traffic-diagnostics -->

![An estate selects a member for live reads, packet capture and performance history, or a named origin for a probe. Each route returns evidence with its own limits.](diagrams/traffic-diagnostics.svg)

[Diagram source](diagrams/traffic-diagnostics.dot) ·
[How a driver selects its route](api/adapter.md#trees-of-drivers)

## Navigate from an application to its evidence

Start with `Estate.inspect_application(application, facets)` or
`Estate.inspect_device(authority, facets)`. These are proposed API names.
A facet is one requested group of information, such as pool health.
Request more facets when the user opens a row. The estate resolves
application stages, DNS publication, ingress listeners, pool members,
monitors and WAF policy to specific authorities.

Use a typed reference for every result and link:

- An estate, application or stage uses its ID and the inventory revision.
- A configured object uses the authority, catalogue kind and full path.
- A member observation also names the physical member and its incarnation.
- A flow, persistence record or log record uses a reference supported by
  its source. If the source has no durable ID, the reference is local to
  the returned sample.

Return the configured object references with the result, so the caller can
open a device read without another search. Name and address search can
use a previously loaded configuration index. A traffic search still sends
an explicit typed filter to its members.

### Member operations

Keep the device operations useful without an estate. The host can use
them through native language bindings or combine them across members.
The table specifies proposed operations. Each native carrier needs a
qualified route before the SDK can report that it supports the operation.

| Device operation | Input and result |
| --- | --- |
| `identity`, `component_versions` | Select the device, TMOS, ASM module, signature packages or data databases of interest. Report the version or revision, observation time and provenance separately. An update timestamp does not replace a version. |
| `configuration`, `find_objects` | Read a typed object key or names in a selected scope. Follow explicit references with depth and object limits. Return field coverage and the object revision. |
| `pool_health`, `device_health` | Read the named pool or an explicit set, then sample monitor state, availability, enabled state and reason. Device health includes the requested management, platform, failover or sync checks. |
| `search_connections`, `search_persistence` | Submit one selective member query with a deadline and reply limits. Return connection legs or persistence choices with the applied filter and coverage. |
| `lookup_geo_ip` | Look up one address on the selected member. Return the geography fields the installed database gives, and its revision when available. |
| `lookup_ip_reputation` | Look up one address against the selected local reputation source. Report categories, the database evidence used, and whether the source answered. |
| `lookup_dwbl` | Look up one address against a named dynamic policy or feed on the member. Return the decision, matching scope and its provenance. A list statistic alone cannot answer this lookup. |
| `database_info`, `lookup_group_entry` | Describe the named database or group, its type and revision. Look up a single typed key in a named data group where the native source can do that. Keep group records separate from system database variables and IP intelligence feeds. |
| `tls_configuration`, `run_probe` | Follow the listener's client and server profile references to public certificate metadata. Run a separate handshake from a selected origin for the peer certificate and negotiated details. |
| `read_log` | Read an LTM or audit log window or one continuation. Return log records, the cursor if supported, and any gap. Keep the two streams separate. |

The SDK already has named configuration reads, component identity,
statistics, baseline checks and the bounded-in-time LTM log route.
The REST route inventory records reads of the IP reputation status and
the DWBL statistics endpoints. Those entries do not establish that the
SDK can answer an address lookup from the same route.
See [F5's IP Intelligence status reference](https://docs.f5.com/cli/tmsh-reference/16.0.0/modules/sys/sys_iprep-status/)
and [F5's audit logging reference](https://techdocs.f5.com/kb/en-us/products/big-ip_ltm/manuals/product/tmos-concepts-11-5-0/11.html).

### Inspect ASM and Advanced WAF

Read provisioning, process status, installed product packages and
signature package history as separate facets. For example, an installed
ASM package can exist before a module is provisioned. The product
package version does not give the date or version of the active attack
signature database.

Two read-only lab sessions on BIG-IP 21.1.0.4 build 0.0.3 confirmed
nominal ASM provisioning and running ASM processes. The following
table records the qualified observations and the remaining work.

| Surface | Lab observation | SDK use |
| --- | --- | --- |
| `list sys provision asm level` | `nominal`. | Read the typed provisioning object. |
| RPM metadata and exact process names | The ASM package family was installed. Config server, logging, scheduler and data-plane processes were visible. | Distinguish installed build and process presence from readiness and traffic enforcement. |
| `tmsh help asm policy` | Policy command help was available. | Prefer named typed REST policy reads for current configuration and attachments. Use policy reads to identify the configured virtual servers. |
| `get-signatures --help` | The installed tool takes an explicit output file. | Treat full signature export as a separate artefact operation. Prefer a named REST signature read for one record. |
| `show analytics asm-violation report` | The command below returned status 0 with no report rows in stdout. | Candidate for a bounded per-virtual report. Verify a populated response and the meaning of the empty reply. |
| `show analytics asm-policy-changes report` | The command below returned status 0 with no report rows in stdout. | Candidate for policy-change counts. Verify populated rows before enabling a typed decoder. |

The two analytics commands used a recent ten-minute window and a
five-row limit:

```text
show analytics asm-violation report view-by virtual measures { requests } field-fmt limit 5 range now--now-10m
show analytics asm-policy-changes report view-by policy field-fmt limit 5 range now--now-10m
```

The catalogue records GETs for the ASM signature and live-update
installation collections. To report the active signature database,
verify which exact native field identifies the installed revision
and how it differs from upload and installation history. Pin the
result to the member and software build. The lab checks did not
exercise signature export, updates or generated WAF events.
[F5 documents violation reports](https://clouddocs.f5.com/cli/tmsh-reference/v16/modules/analytics/analytics_asm-violation_report.html),
[ASM policy reads](https://clouddocs.f5.com/cli/tmsh-reference/v16/modules/asm/asm_policy.html)
and [signature installation records](https://my.f5.com/manage/s/article/K000150184).

### Show pool health across the estate

Resolve the application's published listeners and their current pool
references. Report health per physical member and pool member. Keep
monitor health, administrative enablement and the estate's serving
decision as separate values. When you aggregate, show which devices
and members answered and which have unknown or stale evidence.

For example, one LTM member can report a pool online while one pool
member is unavailable. The other LTM appliance might be standby with
matching configuration but an older health sample. Return both observations
and the known active member. Use a client-side HTTPS probe when the question
is whether the selected listener serves a request from that origin.

### Bound live requests and expose freshness

Reuse opened drivers and their identity evidence. Batch compatible named
reads on the same member when the native route supports it. Share
in-progress identical reads across requests with the same authority and
access scope. Cancel obsolete searches before issuing additional reads.

A result carries its request ID, authority, member, source, observation
window, addressed scope and coverage. Distinguish a known absence, an
unknown value, a refusal, a limit and stale evidence. Use the configuration
revision on cached object data. For operational data state the sample time
and cache age. Current connection or persistence search requests use fresh
member evidence by default.

Use separate request budgets for configuration, packet probes,
operational statistics and logs. A missing slow facet must leave an explicit
per-facet result while other facets can return. An estate search bounds
concurrent member reads and preserves the evidence from each member.

## Filter records on the member

The current REST connection sampler selects a listener port on the
member. It checks the member and software build around the read and
returns both legs of a reported connection. See the
[existing connection-table example](../../bindings/python/docs/index.md#sample-a-connection-table).

For a support search, the request must name the authority, table and a
selective filter. The adaptor qualifies the filter against the driver
and the device build. The driver sends the native filter before it
receives data. The adaptor adds identity, timestamps and coverage.
An unsupported filter gives an explicit refusal. The read never
expands to a full table because a filtered route is unavailable.

| Table | Filters to qualify | Fields that explain the result |
| --- | --- | --- |
| Connections | Addresses and ports on each leg, protocol and virtual server | Client, listener, appliance-side source and origin. Include the route domain and any TMM or slot information that the member gives. |
| LTM persistence | Virtual server, pool, mode, client or member address where the native mode supports them | Lookup scope, selected member, age and live source. Keep a raw persistence key out of the default result. |
| DNS persistence | DNS key and any qualified member or record selectors | The DNS decision and its source. Use the DNS capability separately from LTM persistence. |

F5 documents native selectors for
[connections](https://docs.f5.com/cli/tmsh-reference/17.1.0/modules/sys/sys_connection/)
and [LTM persistence records](https://docs.f5.com/cli/tmsh-reference/17.0.0/modules/ltm/ltm_persistence_persist-records/). The
[DNS persistence command](https://docs.f5.com/cli/tmsh-reference/15.0.0/modules/gtm/gtm_persist/) also documents a native row limit.
A documented selector is a candidate for qualification on the actual
carrier and build.

### Bound interactive reads

Give each request a deadline, byte limit and row limit. Prefer a driver
that can apply row limits or continuation at the source. When only a
local limit is available, mark where the limit was applied. A byte
limit on the reply bounds transport and decode work in the SDK. It
does not establish the amount of work done by the appliance.

A page or sample carries the requested and applied filter, member,
start and end time, coverage and the native result. Mark an incomplete
or interrupted read as incomplete. A complete empty response means
that the selected scope returned no rows during that read. It does
not prove that traffic never flowed.

For repeated searches, keep the adaptor and its driver sessions open.
Cancel obsolete searches, coalesce identical requests in flight, and
limit per-member concurrency before estate fan-out. Reuse a member
identity only under the selected driver's freshness contract. Treat a
member or boot change as a boundary for counter comparisons. Keep a
sample's age visible to callers that choose to retain it.

## Put evidence in estate context

Search the relevant LTM or DNS member after you resolve the
[estate definition](estate-definition.md). Keep active and standby
results separate. A mirrored connection is evidence from the member
that reported it. It does not establish a second serving path.

Correlate results using member, route domain, endpoint tuple and
observation time. Use [the object model](object-model.md) to link
the virtual server, pools and profiles. Use the public
[BIG-IP traffic map](https://github.com/bitwisecook/bigip-traffic-map)
to explain possible profile and event relations. An observed row can
join those facts. The map alone cannot prove that a request selected
a given pool member or fired an event.

## Run a probe from a named origin

Name the member or external vantage point and its network context.
For example, the management network, a data VLAN and an external
client can reach different addresses. Match the requested origin
through an estate registration. Return the actual origin, destination
and timestamps. A probe result only describes its own origin and time.

| Probe | Small result |
| --- | --- |
| Reachability | Attempted and returned ICMP replies and elapsed time. |
| Route trace | Hop sequence, response or timeout per hop, and the termination reason. |
| DNS | Resolver, query name and type, response code, answers and TTL. |
| TLS handshake | Destination and server name, certificate verification result, negotiated protocol and cipher. |
| HTTP fetch | Method and target, response status and timing, with a bounded optional body. |

Supply these as typed requests to a runner registered by the host.
The runner accepts only the configured destinations and origin for
which it has authority. It uses a deadline, a request count and
reply bounds. A concrete runner may call a system utility, but the
SDK request carries typed parameters and no shell program. Redirects
or a different resolved destination need the runner's destination
policy. Diagnostic payloads and persistence keys use the same
protected logging rules as other device data.

Probes create network traffic. Start them separately from passive
searches and record that origin in the resulting evidence. A failed
probe can be useful evidence of a timeout, refusal or unreachable
path when its origin is confirmed.

## Read statistics for application objects

Start with the configured objects from the application view. Resolve each
listener to its virtual server, pools, and attached profiles. Retain the
member, partition, full object path, and attachment side. Use
`Device::statistics` with that view for the statistic kinds the driver
supports. The current REST virtual-server facet fetches a collection and
joins it to the view. A named view does not reduce this native request.

| Scope | Values to expose | Join rule |
| --- | --- | --- |
| Virtual server | Current, total and maximum connections, bytes and packets. Keep client and server legs separate. | Exact member and virtual-server key. |
| Pool and member | Health, connections, bytes and packets where the source supplies them. | Exact pool, plus member endpoint and route domain when applicable. |
| Client and server TLS profiles | Handshakes, failures, reuse and protocol counters where the native source supplies them. | Exact profile and scope. Use the attachment side where the source identifies it. |
| HTTP, TCP and other profiles | Counts, timings or gauges defined for the profile kind and native source. | Exact profile and scope. A shared profile total belongs to the profile. |

For a fast refresh of one virtual server, use
`Device::samples` and `virtual_statistics` with its exact full path.
This sends a named statistics GET and verifies the row identity.
`pool_health` uses the full pool path and checks each member's
reported pool and endpoint. Both results preserve the member and build.

```rust
use bigip_control::{
    Call, Error, blocking::Device,
    stats::rest::{object::VirtualTarget, pool::PoolTarget},
};

fn collect(device: &Device) -> Result<(), Error> {
    let call = Call::new();
    let samples = device.samples(&call)?;
    let target: VirtualTarget = "/Shop/checkout".parse()?;
    let virtual_stats = samples.virtual_statistics(&call, &target)?;
    let pool: PoolTarget = "/Shop/backend".parse()?;
    let health = samples.pool_health(&call, &pool)?;
    println!("{} fields for {}", virtual_stats.values.len(), virtual_stats.virtual_server);
    println!("{} observed endpoints for {}", health.members.len(), health.pool);
    Ok(())
}
```

Use `tls_profile_statistics` with a `TlsProfileTarget` and an explicit
Client SSL or Server SSL kind. BIG-IP 21.1.0.4 build 0.0.3 returned named
rows with handshake, failure and session-reuse measurements on both
routes. The SDK checks the exact profile name and kind. It keeps values
whose counter semantics are unknown as numbers. Shared totals belong to
the profile. Link each affected listener to the same profile observation.

Return each value with its stable statistic ID, unit, value type, native
scope, time window, member and source. Mark counters, gauges and maxima
separately. Compare two counters only when both samples describe the same
member, scope, source and counter epoch. Treat a restart, reset or member
change as a gap when calculating rates. Unknown or unobserved values stay
unknown.

An external collector can map the object and member references to
OpenTelemetry resource attributes. It can correlate a sample with log and
trace windows using time, the application and the member. Add a request
or trace ID only when the source observed it. Keep client addresses,
connection tuples and raw diagnostic text out of metric labels. This
keeps one metric series per intended aggregation and avoids disclosing
traffic records through labels.

## Capture and fetch packets

Use `Device::capture_packets` with one exact member and a qualified
capture carrier. It takes an interface, typed filter and hard limits.
The returned handle keeps the carrier and file generation. Fetch
checks the byte limit, digest and classic PCAP packet boundaries.
Discard can remove only the generation that the carrier recorded.
A stock device without this carrier refuses before it sends a command.

The default `CaptureFormat::Classic` counts every record as a packet.
Select `request.with_format(CaptureFormat::F5FileInfo)` with a qualified
BIG-IP carrier that emits Ethernet PCAP 2.4. Set a snapshot of at least
28 bytes to make the frame marker visible. The SDK allows one complete
file-information frame at the start and preserves all its bytes. This
frame uses byte budget without consuming the traffic packet count. The
request reserves up to one snapshot and one record header for it. A
later, repeated or truncated file-information frame fails validation.
The frame can contain the command, software version and hostname. Apply
the same access and retention rules as for captured traffic.
[F5 Wireshark capture guide](https://clouddocs.f5.com/training/community/adc/html/class4/module1/lab06.html)

The legacy `Device::make_artefact` capture path uses `tcpdump` and
gives an `ArtefactRef` after completion. `Device::fetch_artefact`
checks its byte limit and digest. A legacy reference carries no
member or boot identity. The legacy rotation timer is checked by
the packet callback and cannot establish a hard deadline on an
idle interface. The checked capture route requires a separate
watchdog and exclusive output from its carrier.
[See the tcpdump 4.9.3 packet callback](https://github.com/the-tcpdump-group/tcpdump/blob/tcpdump-4.9.3/tcpdump.c#L2170-L2217).

F5 documents TMM interface forms such as `0.0:nnn` and the use of
`-c` to bound the packet count. The capture scope includes the actual
interface and filter. A port filter can exclude later IP fragments, so
use a qualified address filter when the investigation needs those
fragments. [F5 packet capture guidance](https://my.f5.com/manage/s/article/K45654620)
and [F5 guidance on fragmented DNS](https://my.f5.com/manage/s/article/K000160285)
describe these cases.

Use a unique output name reserved for this capture and a member-specific
qualified route. The output path must be positively absent before the
command can run. This preflight and the subsequent native command are two
operations. If the reply is lost, check the exact process and file before
deciding whether the capture terminated. A downloaded PCAP can contain
credentials or application payloads. Treat the bytes and the local output
as protected data, and give them a separate retention period.

For an interactive tool, add a member-bound capture session with explicit
start, status, stop, fetch and discard operations:

1. Qualify the exact member, interface, filter and policy. Reserve a
   unique output and enforce device-side time, packet and byte limits.
2. Start once. Retain the process and file identity. Track whether the
   request started the process, is still running, stopped or is in doubt.
3. Stop only the named process. Confirm it exited and closed the file.
   Return packet and drop counts where verified.
4. Fetch in bounded chunks over the qualified file carrier, checking
   length and digest. Bind the receipt to the capture, member, time and
   scope. A partial fetch leaves the original output available for review.
5. Discard only the owned file after verifying its identity. Report any
   file or process whose state or ownership remains unknown.

The existing artefact path is synchronous. Interactive stop, remote
process ownership, streaming fetch and live qualification of the
capture limits require separate work. An estate caller can select one
member and then use that member's capture operation.

## Fetch historical performance data

BIG-IP records some performance series in round-robin databases (RRDs).
These series have sample intervals, consolidation functions and retention
windows. They can differ from live counters even on the same device.
[F5 describes the performance data sources and sampling intervals](https://my.f5.com/manage/s/article/K000158852).

Use `stats::history::SOURCES` for the two device-level source IDs and their
portable metric definitions. These definitions give units for the portable
projection. Native data source names, retention and intervals require
evidence from the appliance build.

On BIG-IP 21.1.0.4 build 0.0.3, the reviewed `connections` and `throughput`
files had RRD header version `0003` and a 10-second primary step. Their
AVERAGE archives used 10-second, 30-second, 1-minute and 10-minute intervals,
with nominal retention of 3 hours, 24 hours, 7 days and 30 days respectively.
The inventory did not establish the populated range. On that appliance,
`/var/rrd` was a symlink. The SDK does not open it.

`Device::read_history_with` takes one source ID, exact member and build, UTC
window, byte limit and caller-supplied provider. The provider keeps the read on
the selected member and exports a consistent snapshot. The adaptor checks
the origin before and after the read, compares the receipt to the bounded
reply, and checks the actual start, end, sample step and metric columns.
`PortableJsonV1` retains unknown samples, the consolidation function, an
optional last update and the provider's resampling evidence. A valid reply
can cover only part of the requested window.

The native RRD route is open qualification work. A built-in carrier must
resolve a reviewed source ID to one file on the exact build, refuse symlinks,
identify the file format and establish a consistent snapshot during updates.
Ordinary SFTP download only proves the bytes it received. The catalogue
currently lists no qualified native build, so an RRD request refuses before
provider or device access. Device aggregates stay separate from per-object
history.

### Qualify a stock appliance reader

The stock transports do not currently qualify raw RRD or portable export.
The SSH file carrier gets path metadata before a separate open and can fall
back to shell reads by pathname. A shell read can reuse an authenticated
login. Its reply limit applies after data reaches the carrier, and the
file-transfer grant applies to the catalogue's existing file areas. These
interfaces do not establish an RRD-specific grant, a no-follow open or a
stable view of bytes that `statsd` updates.

Start with one reviewed member on 21.1.0.4 build 0.0.3. Use the fixed
`connections` and `throughput` sources in the observed physical directory
`/shared/rrd.1.2`. That directory is specific to the reviewed appliance
layout. Qualify it separately before using it on another member or build.

1. Establish the exact management peer, member, build and boot instance on
   the connection that reads the data. Verify the account's permission for
   this named history operation on that connection. A separate connection
   or the general file-transfer grant cannot supply that evidence.
2. Resolve the typed source within the fixed directory. Reject symlinks in
   the directory path and at the final name. Open the regular file read-only,
   check its identity, header and size through that handle, and use that same
   object for the read. For raw export, refuse an over-limit file before
   transferring bytes. Never use the `/var/rrd` symlink or reopen the path
   after the checks.
3. Identify the installed reader and writer, including the `statsd` or
   `rrdshim` implementation. Verify that the reader and every active writer
   honour the same lock on the opened file for the full read, or use a
   documented consistent snapshot. Exercise the qualified mechanism during
   normal updates. A readable header, matching sizes or a digest of the
   returned bytes does not establish a consistent snapshot. [Upstream RRDtool
   fetch uses a reader lock](https://github.com/oetiker/rrdtool-1.x/blob/master/src/rrd_fetch.c).
4. For portable output, bound the selected columns, interval, row count and
   encoded bytes on the appliance before transfer. Use the actual returned
   step, preserve unknowns and reject a wider time window. Verify cancellation,
   insufficient output budget and a lost connection without an export
   receipt. Keep cache flushes and service changes out of the reader.
   [RRDtool documents resolution selection and daemon flushing](https://oss.oetiker.ch/rrdtool/doc/rrdfetch.en.html).

Keep the stock route closed until those checks pass. Use the existing
`HistoryProvider` contract for a separately qualified provider.

## Read logs now and resume them later

Start with bounded LTM and audit reads per member. A log cursor must name
its source, stream and incarnation. Use a native file or transport position
when available. A timestamp query alone can repeat records or miss a
record with the same time. If the source offers only time ranges, return an
overlap window and describe its deduplication limits. Expose a gap when
rotation, retention, access or a member change prevents continuation.

A later agent can persist the cursor and read a new window. It can turn
LTM monitor messages into health events and audit records into change
events. Keep the log timestamp, collection timestamp and raw evidence
reference. An audit event can indicate that configuration changed. Read
the object again to establish the resulting state. Use periodic live
health samples to check periods with missing log evidence. The SDK read
operations do not start a log follower or retain a history.

## Verify the support path

Run contract fixtures for IPv4 and IPv6, distinct route domains,
different client and server legs, mirrored state, truncated replies,
no matching records and origin mismatch. Check that the input filter
reaches the driver, that widening is refused, and that no result
passes a limit without reporting it.

Before enabling a new native route, measure zero-match, selective
match and capped responses on the qualified build. Record the native
requests per search, time to first result, bytes transferred, peak
decode memory, and per-member refusal or timeout rate. Report source
and local limits separately. Compare the selectable filter against
the known sample rather than making an unfiltered production scan.
