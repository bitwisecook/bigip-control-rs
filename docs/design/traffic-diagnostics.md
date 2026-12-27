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
and [LTM persistence records](https://docs.f5.com/cli/tmsh-reference/15.0.0/modules/ltm/ltm_persistence_persist-records/).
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
