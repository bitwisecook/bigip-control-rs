# Search live traffic and run estate probes

Use this design for a support tool that follows traffic through an estate.
A [device](api/adapter.md) reads one BIG-IP member. An
[estate](estate-definition.md) selects the members and probe origins that
can answer the question. The support tool presents the results together
and keeps the source of each observation.

<a id="traffic-diagnostics-flow"></a>

<!-- diagram: linked traffic-diagnostics -->

![A support request can read a filtered member table or run a probe from a named origin. Both return evidence for the same investigation.](diagrams/traffic-diagnostics.svg)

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
