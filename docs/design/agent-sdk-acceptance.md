# SDK acceptance from the agent work

Use this checklist with the [binding parity plan](binding-parity.md), the
[existing acceptance evidence](acceptance-evidence.md) and the
[estate recovery matrix](estate-recovery-matrix.md). The reference baseline is
the Control Offsite engineering handoff at `c49d60048bf166f81513f70dc8ab78e2f41c9d8b`.
Agent and fixture results inform the contract. Closure requires the reference
consumer to use the published SDK entry point for the matching case.

## SDK work

| Area | Work to close | First consumer check |
| --- | --- | --- |
| Inventory and saved state | Add bounded typed collection reads with continuation, provenance, coverage and observation revision. Distinguish running and saved configuration, and expose exact scoped rereads. | Replace an agent inventory shim. Interrupt and resume a scan, then invalidate its continuation when the source revision changes. Keep unknown fields and scoped object identities. |
| Live traffic and health | Keep both sides of connection translation. Add scoped tuple and persistence queries with bounded collection and timestamps. Separate administrative state, monitor state, priority eligibility, traffic-group role and iQuery state. | Follow an actual connection through translation and preserve attribution when the same IP occurs in multiple scopes. Report timeout and truncation separately from an empty table. |
| Probes and vantage | Bind each approved probe to its execution point, destination, requested protocol, trust policy and deadline. Return the observed protocol, peer and result with the applied source scope. | Compare HTTP/1.1 and HTTP/3 through one listener and from the backend vantage. Verify an unavailable UDP path fails the HTTP/3 request while the TCP path continues to serve. |
| Logs, statistics and files | Add bounded, cancellable streaming for logs and protected artefacts. Preserve rotation gaps, source identity, sample time, length and digest. Qualify RRD reads by device, build, metric and window. | Replace the agent's read and audit-refresh shims. Exercise log rotation, a narrow reread after save, and archive streaming into a caller-owned sink. |
| Estate observation and onboarding | Keep configured topology, modelled paths and observed data separate. Provide versioned graph fragments and scoped readiness evidence. Support brownfield reads without workload adoption or write permission. | Discover a hand-managed pair and a multi-site DNS estate. Keep role, placement and the unobserved segments visible. |
| Workload attribution and planning | Expose a replaceable, bidirectional binding provider that reports source revision, conflicts and shared dependencies. Make placement a pure operation over immutable evidence and host rules. | Swap a description-based binding resolver for a sidecar, then replay placement with the same ownership and refusal rules. |
| Native and declared effects | Use typed engine footprints, capability checks, protected inputs and independent readback. Distinguish the saved declaration from realised objects. Preserve uncertain delivery across restart. | Route one native and one AS3 change through the checked submission and inspection API and verify the same outcomes when a reply is lost. |
| Distributed execution | Define versioned plans, receipts, atomic admission, scoped reservations, assignment epochs and durable submit permits. Provide conformance tests for replaceable workers and stores. | Replace a worker and coordinator after a possible send. Refuse an expired or duplicate permit before dispatch and preserve inspection evidence. |
| HA, ConfigSync and maintenance | Establish current ownership and peer evidence per traffic group. Check replacement readiness, scoped sync, drain and entry separately. | Verify a replacement before draining, and verify all affected traffic groups independently for an active/active maintenance case. |
| TLS proof | Resolve effective bindings and require fresh, attributable serving evidence for each physical member and selector at the approved inventory revision. Keep certificate expiry inventory independently usable. | On one recovered issuance order, hold when one selector serves a fallback even if configuration agrees everywhere. Reconcile all selectors with fresh evidence before completing. |
| Encrypted UCS | Pin the archive and restore operation to a physical member. Use a protected streaming sink and independent inspection after a lost reply. Qualify same-appliance and replacement restore separately. | Verify the archive digest and restore effect through a reference consumer using host-supplied storage and secret references. |
| Native bindings | Inventory every applicable Rust public contract. Expose native types, errors, lifecycle, cancellation and recovery in each binding. Native packages call the library in process. WebAssembly covers portable contracts and uses an explicit trusted host for privileged operations. | Run installed consumer tests with no SDK bridge executable available. Compare dispatch counts, exact integers, refusal types, receipt state and cancellation effects. |
| Structured logs and OpenTelemetry | Reuse the [telemetry provider contracts](api/operations.md#telemetry-without-coupling). Expose structured events and optional host-configured OpenTelemetry logs, traces and metrics. Keep stable run and attempt IDs independent of sampling. | Correlate an SDK call and its queued work across restart. Verify redaction, bounded metric labels and unchanged execution with export disabled or unavailable. |

## Protocol and vantage evidence

### Probe an exact application HTTP protocol

Enable the HTTP probe feature on the Rust SDK to use the native application
transport from the probe host. Pass a literal socket address and an independent
application authority. The authority supplies the TLS verification name and,
by default, the HTTP authority. A reviewed Host override is available for
HTTP/1.x.

```rust
use bigip_control::transport::{https::CaCertificates, probe};
use std::time::Duration;

let request = probe::Request {
    source: probe::Source {
        vantage: "client-vlan".into(),
        scope_revision: scope_revision.to_owned(),
    },
    endpoint: "192.0.2.42:443".parse()?,
    authority: "checkout.example.test".parse()?,
    resource: probe::origin_path("/health")?,
    http_host: None,
    protocol: probe::Protocol::Http3,
    verb: probe::Verb::Head,
    trust: probe::Trust::Tls {
        roots: Some(CaCertificates::from_pem(root_bundle)?),
        leaf_sha256: Some(reviewed_fingerprint),
    },
    timeout: Duration::from_secs(3),
};
let evidence = probe::observe(&request).await?;
```

The result retains the effective peer, the caller's vantage and scope
revision, requested and observed protocol, and verification name and exact
leaf digest for TLS. The local socket address is included when the transport
can report it. Duration measures complete response headers. A redirect or a
server error is returned as an observed status. The transport follows no
redirects and makes no protocol fallback. Only bounded allowlisted response
headers are returned.

Compare HTTP/1.1 and HTTP/3 from the same probe host, then repeat at the
backend vantage. On a disabled UDP listener the HTTP/3 call fails within its
own deadline. Evaluate the TCP path with a separate request. Native socket
access is host-side. Use the [browser HTTP receipt verifier](../../bindings/wasm/README.md#import-native-http-probe-evidence)
to admit evidence from an authenticated, authorized host. Its portable
checks bind the receipt to an independently reviewed request, start window,
deadline and trust policy. It uses the collector's peer and TLS observations.


The RC4 packaged probe verified HTTP/3 through the lab1 and lab2 client VLANs.
Disabling the scoped UDP virtual made the HTTP/3 request time out, while
HTTP/1.1 through the corresponding TCP virtual still returned 200. The server
vantage separately reached the fixture origin. These observations distinguish
the client-side path, the selected backend and the direct backend control.

An isolated K3s test used the exact published probe image and existing broker
mTLS to verify HTTP/1.1 and HTTP/3 against an in-cluster fixture. Keep this
transport and package evidence separate from the appliance data path and from
the SDK consumer check. For SDK closure, exercise the named probe through the
published entry point and retain execution vantage, requested and observed
protocol, member and peer identity where applicable, certificate verification,
scope and the bounded failure. [Live VLAN evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bc19bcf59809291430ec5ac05fffaee87541070e/docs/lab-validation.md#client-and-server-vlan-probes)
· [Packaged K3s probe evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bc19bcf59809291430ec5ac05fffaee87541070e/docs/rc4-k3s-quic-evidence.json)

The staged K3s management probes verified the independently observed leaf and
configured trust anchor for lab1 and lab2. These exact-pin jobs omitted SNI
and hostname verification. A wrong pin produced `certificate_pin_mismatch`.
Lab3 still yielded certificate metadata with the chain unverified because its
issuer was unavailable. The SDK consumer check must expose the requested
trust policy, the checks performed, and any unverified peer evidence. Exercise
the wrong-pin and missing-issuer paths through the same published probe API.
[Management TLS evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/fc7c9913980392b7ce38a7418f5f558d7d558b04/docs/lab-validation.md#management-tls-trust-on-lab13)

The subsequent physical K3s broker jobs confirmed chain and exact leaf on
lab1 and lab2. Lab3 reported `unknown_issuer` and retained unverified peer
metadata. Separate controls returned `name_mismatch` and
`certificate_pin_mismatch`. Carry those distinctions through the published
SDK probe and installed bindings, including what was checked, and verify
lab3 again when its issuer is available.
[Physical management probe evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/probe-certificate-reasons-evidence.json)

The published Support Tool job was exercised after exact appliance IP search
on both the isolated K3s deployment and the live management ingress. The
staged probe matched the management leaf pins on lab1 and lab2 and reported
the missing issuer on lab3. Chrome verified the result with its request ID,
vantage and observation time on desktop and at 430 px. The authenticated
browser channel refused unpublished jobs and direct requests to service-only
routes. In the SDK replay, return the outcome with its exact request scope,
trust checks, observation time and vantage. Exercise both refusals without
dispatching either job and preserve independent inventory and traffic reads
from the same session.
[Packaged named probe evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/91249c88ce12f55fd12dd431e309848f818d8ba5/docs/browser-probe-lab-evidence.json)
· [Management ingress evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/91249c88ce12f55fd12dd431e309848f818d8ba5/docs/management-live-probes-evidence.json)

On lab3, each backend returned HTTP 200 on direct reads from both VLANs. The
pool virtual accepted TCP and reset before delivering HTTP headers. Connection
table evidence identified the translated source and selected backend. Scoped
header capture on the two guest data taps observed no matching translated leg
during the forwarded requests. The precise TMM cause remains open. In a
connected SDK replay, attribute every tuple to its collection source and time,
retain the requested vantage and capture scope, and represent a backend
selection independently from observed packet traversal.
[HTTP reset and translation evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/fc7c9913980392b7ce38a7418f5f558d7d558b04/docs/lab-validation.md#lab3-http-reset-from-both-vlans)

The staged lab3 railroad added two inferred local virtual links. Each
requires a unique exact device, partition, route domain, address and port
match. The repeat server-VLAN probe again reached both backends directly,
while the front VIP reset before headers. The connection table identified
the selected member and SNAT tuple. Preserve inferred configuration links
as such, leave ambiguous candidates unlinked, and keep direct results,
observed translations and packet capture independently attributable. The
internal reset cause remains unproved.
[Lab3 local endpoint and repeat evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/91249c88ce12f55fd12dd431e309848f818d8ba5/docs/lab3-local-endpoint-evidence.json)

## Shared TLS renewal across physical members

The reference rollout reused one Pebble DNS-01 order across lab1 and lab2.
It scoped verification to four selectors, one SNI listener and one reviewed
iRule listener on each member. All four configuration reads reported the
replacement serial. A fresh handshake on the lab2 iRule listener returned
the fallback leaf, so the rollout stayed on hold even with all four rows
present. After the selector was restored, fresh evidence for all four paths
matched the replacement within the same inventory revision. An independent
client checked hostname and trust chain on each path.
[Selector evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/f2bad985985006f4276c95e129e649d274f69ae3/docs/fleet-renewal-evidence.json)

Use the same sequence in the SDK consumer check.

1. Pin the issuance generation, expected public leaf identity and exact
   inventory revision. Key observations by physical member, virtual server
   and selector. Preserve configured and served identity independently,
   including observation time and probe attribution.
2. Return the exact mismatched selector and hold completion and retirement
   even when inventory coverage is full and configuration agrees. Keep
   missing, stale and mismatched observations distinguishable.
3. Reconcile with fresh evidence for all four paths on the same issuance
   order. Exercise a changed inventory revision separately and require
   verification against the new scope before counting its selectors.

The separate read-only expiry pass returned numeric expiry for all 17
configured certificate objects across lab1, lab2 and lab3. It ran no serving
handshakes. The SDK consumer should expose inventory coverage and expiry
without requiring issuance, private key access, or a reachable TLS listener.
The Pebble run qualifies the reference paths. Published SDK consumer
conformance and qualification for other CAs and selection paths remain open.
[Expiry evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/f2bad985985006f4276c95e129e649d274f69ae3/docs/lab123-expiry-evidence.json)

## Encrypted UCS recovery across worker restarts

The [Rust streaming entry](api/adaptor.md#stream-a-verified-encrypted-ucs)
checks the enrolled REST member and the encrypted archive's exact reference
while streaming bounded parts into a caller-owned staged writer. The local
public SDK fixture checks two-part delivery, a changed member or digest,
cancellation, sink refusal and withholding the receipt on incomplete output.
Binding and live appliance qualification remain open for this entry.

Start with a fresh private journal on durable storage. Publish one encrypted
archive, interrupt cleanup, and restart the worker with the same journal.
Require the same window and archive receipt after restart, successful retirement
of the owned device artefact, and zero newly admitted work on a third invocation
in the same window. Exercise reopening an existing journal at its original path
as a separate compatibility case.

The Control Offsite release workflow defines the three-invocation check using a
packaged CronJob, a fresh persistent volume, and an isolated fixture appliance.
The immutable RC4 chart returned `invalid_data` on a fresh claim. A corrected
chart using the same RC4 device-operations image published the encrypted
archive, resumed cleanup in a replacement Job and admitted zero duplicate
work on replay. The exact RC5 archive checksums and all eleven deployed image
configuration IDs matched in an isolated K3s namespace. The exact chart
passed Helm smoke and two authenticated browser protocol checks, along with
Chrome checks of both UIs. Its encrypted backup passed on a new persistent
claim, resumed cleanup in a replacement Job and suppressed duplicate replay.
[RC5 deployment and backup receipt](https://github.com/bitwisecook/bigip-estate-reference/blob/390b89b96e7c1b6a1aee60baf11ae25df4ff1c0d/docs/rc5-k3s-evidence.json)

The exact RC6 archive matched the tag's source lock and all eleven image
configuration IDs in isolated K3s. Helm, two authenticated browser protocol
checks, both Chrome UIs, and the same three-invocation encrypted backup check
passed. At qualification, registry publication was queued and the live lab was
using newer staged agent, broker and Support Tool builds. Validate registry
installation and the current immutable pins separately from the archive test.
[RC6 deployment and backup receipt](https://github.com/bitwisecook/bigip-estate-reference/blob/7030ed63bd032aa4db812d75445ad178e56ca59d/docs/rc6-k3s-evidence.json)

The immutable RC7 archive installed in an isolated physical K3s namespace.
All eleven imported and seven running image identities matched the archive.
Helm smoke, authenticated browser checks and encrypted backup recovery on a
fresh claim passed. A replacement Job resumed the accepted archive and the
same-window replay published no duplicate. GHCR publication later completed.
The lab's pull attempt timed out at DNS and a separate laptop pull received
HTTP 403. The offline importer matched all eleven image config IDs and
refused both a corrupt checksum and an incorrect config digest. Registry
installation with approved pull access and the SDK consumer's protected-sink
and recovery run remain separate acceptance checks.
[RC7 archive and K3s evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/rc7-k3s-evidence.json)

The independent lab2 capture establishes appliance-side encrypted backup
evidence. SDK acceptance requires the reference consumer to repeat its checks
through the public SDK carrier, streaming sink and recovery API. [Packaged
recovery gate](https://github.com/bitwisecook/bigip-estate-reference/blob/13cb23d7d249cfb23bf7ffa0a943b2b7d7b6b3ce/docs/k3s-lab.md#backup-scheduling-on-k3s)
· [Lab2 and K3s evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/4b14f83848884ad6698f34af865a43ffffaaa09c/docs/lab-validation.md#lab2-encrypted-backup-and-k3s-journal-recovery)

Ten archive-verified RC7 container image bases were promoted in the live
management and execution namespaces. The agent, broker, probe and Support
Tool retained staged binaries or assets. Management regression passed on
lab1–3. An approved lab1 native run reached independent iControl REST
verification and advanced the Iggy consumer from offset 7 to 8. A separate
ownership conflict preserved the existing pool and settled offset 9.
Chrome showed both outcomes. Scratch cleanup and removal of the marker
from Support Tool were verified. Repeat the connected SDK checks on one
immutable deployment that includes the current staged components.
[RC7 live image and execution evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/63c4d5ce7fee980ca4d76dc5378cbdff8afee5c0/docs/rc7-live-lab-evidence.json)

The RC8 archive passed packaged Helm and Chrome checks in an isolated
K3s namespace. A separate live promotion matched ten RC8 image bases and
retained the staged overlays. Management checks passed on lab1–3. One
approved lab1 write reached verified state and advanced the Iggy consumer
from offset 9 to 10. The isolated packaged static origin ran as the
expected non-root identity, returned the browser Wasm asset on GET and
HEAD, and returned 404 for hidden and missing paths. The hosted static
origin job was queued at promotion. Keep the static-serving check, the
browser SDK runtime replay and live device-carrier acceptance distinct.
[RC8 packaged fixture](https://github.com/bitwisecook/bigip-estate-reference/blob/d0c9cffade08ae6500fc0547cb0a1ec68be45f0d/docs/rc8-k3s-evidence.json)
· [RC8 live regression and static-origin receipt](https://github.com/bitwisecook/bigip-estate-reference/blob/d0c9cffade08ae6500fc0547cb0a1ec68be45f0d/docs/rc8-live-lab-evidence.json)

## Published Rust traffic reads

The reference consumer at SDK main `c5441fcc24562ef65e1d46fbd0d0144195c9f8d665abba4e05fe13bda4436987`
passed nine statistics fixtures and read a held HTTP/1.1 connection on lab1
and lab2, both at TMOS 21.1.0.4 build 0.0.3. Public `RestSamples` used a
read-only `HttpExchange` over pinned SSH to appliance-local iControl REST.
Each read confirmed physical identity, matched the client, listener and
origin, and observed counters on both legs. Idle controls returned zero
rows. A bounded LTM log range read also completed with zero lines. Lab3 was
outside this SDK-specific fixture. Keep cursor-based audit and LTM reads,
wider IP selectors, persistence, the installed binding replays and RRD
qualification open.
[Published Rust SDK traffic evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/sdk-live-traffic-evidence.json)

## Audit refresh and federated queries

With periodic collection disabled, lab1 and lab2 audit events brought scratch
pool create, rename and delete operations into brokered search within 9.95
seconds. Each operation advanced the discovery revision. To qualify the SDK
consumer, run the same sequence against a fixed collection plan and verify
that the affected scopes are reread, untouched scopes retain their source
timestamps, and a failed refresh preserves the prior complete revision.
[Audit refresh evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/390b89b96e7c1b6a1aee60baf11ae25df4ff1c0d/docs/lab-validation.md#audit-driven-search-refresh)

The staged read-only F5Q evaluator returned scoped configuration, graph
relationships and source-grouped scalars through the authenticated broker in
Chrome on lab1–3. In the 480-origin fixture, the broker preserved scope and
rejected contradictory device identities. Configuration search and per-agent
F5Q admit up to 2,048 candidate origins. The legacy unpaged inventory route
still caps fan-out at 64. Broker scheduling belongs to the consumer. SDK
acceptance requires immutable source identity and revision, bounded reads,
cancellation, and explicit coverage for missing, refused or conflicting
sources. Repeat the connected query using the published SDK and F5Q packages.
[Live F5Q evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/390b89b96e7c1b6a1aee60baf11ae25df4ff1c0d/docs/lab-validation.md#live-f5q-on-lab13)
· [Fan-out evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/390b89b96e7c1b6a1aee60baf11ae25df4ff1c0d/docs/mock-lab.md#estate-search-across-480-agent-origins)

The private simulator served 4.8 million materialised REST records through
120 agents. Chrome displayed the exact IP results in 379 ms including
debounce, with coverage from all 120 sources. Three sampled property or
absent-name queries returned partial coverage after upstream deadlines.
In isolated index benchmarks, a one-device refresh fell from 132.74 to
11.06 ms at 40,000 records and from 215.40 to 45.30 ms at 112,000 records,
with identical search results. Track collection, decoding and browser
latency separately from index updates. Full-estate runs at 100 million
records and sustained WAN load remain open.
[Sharded search and refresh measurements](https://github.com/bitwisecook/bigip-estate-reference/blob/706b7104d8b48f7021e94401c44dc55df0828d1b/docs/device-scale/index.html#sharded-search)

The paged estate map retains a bounded snapshot and validates tracker
authority and agent incarnation on every page. Chrome covered all 30,000
simulated devices across 120 origins. An isolated 480-origin fixture checked
lease replacement at the same address, a counted gap for an omitted device
and a 16-read concurrency ceiling. The same broker build passed staged
authenticated inventory, identity, IP search, F5Q and RRD checks on lab1–3.
For the published SDK consumer replay, hold one inventory revision across
pages, reject stale source identity and scope on continuation, and report
omitted or timed-out sources explicitly. Map fan-out and snapshot retention
belong to the broker.
[Paged map and coverage evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/706b7104d8b48f7021e94401c44dc55df0828d1b/docs/lab-validation.md)

The staged live-traffic broker uses its own read budget and revalidates the
tracker before returning observations. Its 480-origin fixture kept both
connection and persistence matches from the last shard. Chrome verified a
physical lab1 flow with both legs, the translated source and its source-address
persistence row. Independent TMOS readback verified scratch cleanup. For the
published SDK consumer replay, confirm the exact scoped member, keep tuple
roles and route domains, and distinguish an empty or refused lookup from a
truncated table. Preserve any route that returns a persistence count as such.
[Live traffic evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/a01588193afdefcd2920ca41e6257dce39fb0177/docs/lab-validation.md)

The shaped WAN fixture returned replies from all 2,048 origins. The map and
traffic observations were complete. Search and F5Q reached their result limits
and reported truncation despite full participation. In the SDK consumer replay,
record source participation and result completeness independently. Exercise an
origin beyond the ceiling, a scoped recovery, cancellation and retention of
late-shard attribution. The synthetic timing and concurrency measurements
belong to the tested broker and fixture. Sustained real WAN load remains open.
[Ceiling qualification](https://github.com/bitwisecook/bigip-estate-reference/blob/7030ed63bd032aa4db812d75445ad178e56ca59d/docs/device-scale/estate-ceiling-evidence.json)

A physical lab VM paced 480 synthetic origins across two POPs, through one
POP withdrawal and rejoin. It returned 629 authenticated mixed WebSocket
responses. At 2,048 synthetic origins, weighted admission let an admitted
search finish, refused competing bulk work and independently returned the
narrow site scope. Preserve bounded scope and explicit refusal when running
installed SDK consumers. Physical WAN capacity and the 100-million-object
index remain open.
[Sustained load and weighted admission evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/device-scale/index.html#sustained-wan)

Scoped observation reuses unchanged device rows and retains their links.
The native SQLite cache replaces changed device partitions atomically. The
framed SSH observer commits a revision only after the terminal device count
matches, retaining the last complete revision after an interrupted stream.
The reference exercised a 35,652,159-byte isolated K3s stream, a 120,000-object
mock and staged live lab1–3 reads. In the SDK replay exercise bounded frames,
truncation and cancellation, source identity and a missing terminal frame.
Verify that unchanged source timestamps and cross-device links survive, and
that restart does not expose a partial revision. Keep storage and deployment
choices in the consumer.
[Scoped refresh](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/device-scale/index.html#scoped-snapshot)
· [Partitioned cache](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/device-scale/index.html#partitioned-cache)
· [Framed observation](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/device-scale/index.html#observation-stream)

Opt-in F5Q v2 projection uses one input revision and attaches graph evidence
from that revision, including when a query combines scoped objects and
whole-scope aggregates. The 120,000-object fixture exceeded the v1 input
limit. V2 returned the last device's virtual and pool edge and counted
60,000 virtuals overall and 80 in the selected device. The restored cache
returned the same result with incomplete coverage. The staged Linux build
passed browser checks on lab1–3. In the published SDK and F5Q consumer,
verify projection equivalence, revision-matched graph edges and aggregates,
and coverage after restart independently from a valid result.
[F5Q projection evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/bdfb27b1a2a2cbc85fecf85bff771532ff3d9e4f/docs/device-scale/index.html#f5q-projected)

The live namespace promoted seven RC5 image bases and retained staged overlays
for audit, scale and F5Q. A scoped native lab1 deployment created a verified
pool, and a second run refused an operator-owned pool whose generation stayed
intact. Both Iggy jobs settled. A later check confirmed scratch cleanup. For
SDK acceptance, repeat the successful deployment and ownership refusal through
a published checked SDK consumer and preserve independent readback and queue
settlement. Qualify the current staged overlays in an immutable release.
[Live RC5 deployment and refusal evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/fc7c9913980392b7ce38a7418f5f558d7d558b04/docs/lab-validation.md#live-rc5-promotion)

## Declared pool membership recovery

On lab2, AS3 3.56.0 returned HTTP 422 after an authenticated HTTPS request
and again after the documented management service restart. The declaration
and realised member digests were unchanged. A read of the exact tenant's
historical task classified the internal AS3 authentication denial. In-place membership update and provider-native deletion remain open for
this path.
[Lab2 task and restart evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/7fab0057ec6c937ca8d817addd1cfba269b29801/docs/lab2-as3-provider-receipt-evidence.json)

An isolated K3s fixture, running the candidate worker with the RC6
orchestration runtime, recorded the accepted task on the consumed permit,
classified a late 422, and held drain until independent member readback
matched. The fixture made one submission and archived its provider receipt
after that readback. The reference release build now runs the same receipt
test against the image and worker at the package's pinned revisions.
[Release fixture gate](https://github.com/bitwisecook/bigip-estate-reference/blob/7fab0057ec6c937ca8d817addd1cfba269b29801/deploy/release.sh)

The staged Deployment UI exposes the classified provider receipt and
outstanding independent observation through authenticated, read-only
membership review. An isolated K3s run exercised accepted-task persistence,
a late HTTP 422 and recovery after independent readback. The direct API and
browser access to worker routes were refused. Chrome separately replayed
lab2's historical, identity-checked receipt in an isolated ledger. A fresh
current-tenant dry-run on lab2 repeated the denial and preserved the
original declaration and realised membership. In a later replacement
drill, TMOS refused a listener outside the AS3 pool partition and the
old ingress stayed active. Scoped AS3 deletion again returned 422.
The corrected listener then passed a dry run inside its declaration.
[Listener and provider-native deletion evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/d0c9cffade08ae6500fc0547cb0a1ec68be45f0d/docs/lab2-as3-wave-evidence.json)
[Browser and lab2 receipt evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/63c4d5ce7fee980ca4d76dc5378cbdff8afee5c0/docs/membership-browser-evidence.json)

For the published SDK replay, bind each task observation to the exact
physical member, tenant, task and durable attempt. Preserve the accepted
receipt through restart, return a stable classification with vendor text
redacted, and keep submission counts unchanged during recovery. Verify that
even a completed task leaves drain gated on independent observation of the
expected realised member set. A stale permit, a task from another tenant or
member, or missing or contradictory readback must leave drain held.

## Live maintenance drain and fleet TLS verification

The three-appliance drain used lab1 as upstream, lab2 as the retiring
member and an existing lab3 fallback. Lab1 still counted one established
connection after disabling the retiring member. The worker held entry while
that response remained open. A new request returned HTTP 200 through lab3,
with an independently matched response and advancing fallback counter.
The original response completed through lab2. The worker verified entry
only after a fresh zero count, then released the window. Scratch cleanup
was verified. The public SDK replay should preserve the exact upstream and
member identity and distinguish unavailable counts from observed zero.
[Held-drain device and worker evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/d0c9cffade08ae6500fc0547cb0a1ec68be45f0d/docs/lab123-held-drain-evidence.json)

Separate physical replacement waves used lab1 upstream, lab3 as the
source and lab2 as the replacement. Both native and AS3 waves held the
existing path while lab2 was offline. Each verified replacement readiness
before disabling the old ingress, then verified HTTP 200, the replacement
member counter and drain before maintenance entry. The AS3 listener
belonged to the approved declaration. Its scratch tenant was retired by
checkpoint restore with matching saved configuration and pre-existing
AS3 declaration digests, and positive absence of the scratch declaration,
pool and virtual. Provider-native deletion still needs qualification.
Replay both engines through the public SDK and exercise failure-domain
independence, interrupted failover, ConfigSync and independent owner
readback on the affected traffic groups.
[Native replacement and drain](https://github.com/bitwisecook/bigip-estate-reference/blob/d0c9cffade08ae6500fc0547cb0a1ec68be45f0d/docs/lab123-replacement-evidence.json)
· [AS3 replacement and checkpoint cleanup](https://github.com/bitwisecook/bigip-estate-reference/blob/d0c9cffade08ae6500fc0547cb0a1ec68be45f0d/docs/lab123-as3-replacement-evidence.json)

A single recovered Pebble DNS-01 order supplied the new leaf for four SNI
and reviewed iRule selectors across lab1 and lab2. Both devices reported
the new configured leaf while one lab2 iRule served the fallback. The
rollout stayed incomplete until fresh independent handshakes proved all
four selectors on the same inventory revision, with hostname and chain
verification. Keep configured identity, observed served identity, selector
coverage and the observation's freshness distinct in the public SDK replay.
Missing or mismatched selector evidence must hold completion and preserve
the original order for recovery. A separate read-only inventory returned
numeric expiry for all 17 configured certificate files across lab1 (5),
lab2 (8) and lab3 (4). The inventory read did not perform handshakes. Lab3
was outside the approved renewal scope.
[Renewal and wrong-leaf hold evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/f2bad985985006f4276c95e129e649d274f69ae3/docs/fleet-renewal-evidence.json)
· [Configured expiry evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/f2bad985985006f4276c95e129e649d274f69ae3/docs/lab123-expiry-evidence.json)

### Reconcile the fleet TLS rollout

The later two-device rollout included a default-profile connection with no
SNI on each appliance. It held on the same kind of iRule wrong-leaf result
before all six paths produced matching evidence.
[Default-profile rollout evidence](https://github.com/bitwisecook/bigip-estate-reference/blob/b8dc6f3e7b704ba7111146fbec9428f62894c577/docs/fleet-default-sni-evidence.json)

Use `bigip_control::tls::rollout::verify_rollout` with the reviewed generation,
leaf identity and selector scope. Supply a fresh scoped configuration inventory
and independent handshake receipts. The receipt must identify the physical
member, carry the exercised selector revision, verify the expected name and chain
under the reviewed trust policy, and carry the served leaf. Configure
the no-SNI path with an absent server name and an explicit verification name.
The verifier reports source gaps, stale or duplicate receipts, selector drift
and wrong-leaf evidence for each path.

```rust,ignore
use bigip_control::tls::rollout::verify_rollout;

let verification = verify_rollout(&rollout, &inventory, &handshakes, now_unix_seconds);
if verification.complete() {
    // All approved paths have matching configuration and handshake evidence.
}
```

The public Rust replay uses the serial, selector, observation time and scope
revision from the four- and six-path lab records. Test inputs supply digest
and trust metadata omitted by those records. Live callers supply the
independently observed values and retain the original order in their own
workflow state. The [binding coverage manifest](../../bindings/coverage.toml)
tracks the `tls.verify-rollout` contract. Checked consumer adoption remains
open. The evaluator is portable because it works on supplied evidence.

### Collect native serving evidence

Native Rust collectors can call `bigip_control::transport::https::handshake::verify`
with a literal socket address, a DNS verification name, explicit CA roots and a
deadline. Use `Sni::Send` for a named path and `Sni::Omit` for a default path.
Both modes verify the name and chain and return the served leaf DER, the
fingerprint of the CA root set and the observation start time. The caller still
supplies independent member attribution, selector readback and the reviewed
trust-policy revision. In the browser, pass evidence collected at an approved
vantage to the portable evaluator.

Use `handshake::with_verified_connection` when attribution needs a live
connection. Its callback can match `local_addr()` and `peer_addr()` against the
candidate member's connection table while the socket remains open. Use
`remaining()` to bound those reads. The callback can also send an explicitly
approved application request on that same TLS session. The SDK rejects a
successful callback that finishes after the deadline and closes the socket
on return. The callback's result remains separate from the TLS evidence.

When constructing a Rust rollout receipt, use
`bigip_control::tls::serving::observe` with the reviewed path and the
enrolled listener address. It uses the client's verified name, root-set
fingerprint, handshake start time and leaf DER to make a `HandshakeProof`.
Set the rollout's trust revision with `tls::serving::trust_revision` for the
approved roots. The callback supplies the independently observed physical
member and selector digest. Return an unknown field if the required read
does not establish it. Configuration evidence for `verify_rollout` still
comes from a separate scoped inventory read. The convenience collector is
available in Rust, C, C++, Go, Java, Kotlin, Node.js, Python, Ruby, Swift and Tcl.
The Node adaptor exposes it to both [JavaScript](../../bindings/js/README.md#collect-a-fleet-tls-receipt)
and [TypeScript](../../bindings/js/typescript.md#collect-a-fleet-tls-receipt).
The [Ruby adaptor](../../bindings/ruby/docs/adaptor.md#collect-a-fleet-tls-receipt)
collects it through a block on the verified socket. The
[Tcl adaptor](../../bindings/tcl/docs/reference/adaptor/adaptor.md#collect-a-fleet-tls-receipt)
uses a command prefix with a temporary socket command and an owned receipt dictionary.

The native bindings expose the same scoped inspection in process. Installed
loopback fixtures sent one HTTP HEAD over the verified session, matched the
actual tuple through a separate protected management connection, and checked
closure. Physical member and selector qualification still need the reviewed
live Device Operations workflow.

| Runtime | Scoped inspection guide |
| --- | --- |
| C and C++ | [C](../../bindings/c/docs/index.md#inspect-a-verified-tls-connection) · [C++](../../bindings/cpp/docs/index.md#inspect-a-verified-tls-connection) |
| Go | [Go native adaptor](../../bindings/go/docs/reference/adaptor/index.md#inspect-a-verified-tls-connection) |
| Python | [Python transport](../../bindings/python/docs/reference/adaptor/index.md#inspect-a-verified-tls-connection) |
| Node.js | [JavaScript](../../bindings/js/README.md#inspect-a-verified-tls-connection) · [TypeScript](../../bindings/js/typescript.md#inspect-a-verified-tls-connection) |
| Ruby | [Ruby adaptor](../../bindings/ruby/docs/adaptor.md#inspect-a-verified-tls-connection) |
| Swift | [Swift transport](../../swift-api/documentation/bigiptransport/inspecttls/index.html) |
| JVM | [Java](../../bindings/java/docs/getting-started.md#inspect-a-verified-tls-connection) · [Kotlin](../../bindings/kotlin/docs/getting-started.md#inspect-a-verified-tls-connection) |
| Tcl | [Tcl transport](../../bindings/tcl/docs/reference/adaptor/index.md#inspect-a-verified-tls-connection) |
| Browser | [Evaluate externally collected TLS evidence](../../bindings/wasm/README.md#verify-a-fleet-tls-rollout) |

Device Operations checks traffic-group ownership before and after matching
the exact tuple because a standby can carry a mirrored row. Preserve both
checks and any reviewed HTTP probe during consumer qualification. Run the
inspection at the approved vantage and keep a hold when the tuple, ownership,
or selector evidence is ambiguous. The one-shot probe still closes its
connection before returning. The [binding coverage manifest](../../bindings/coverage.toml)
tracks the scoped Rust transport entry point separately as `transport.tls-inspection`.

### Match an exact client-side TCP tuple

Use `bigip_control::stats::tmsh::TmshSamples` with the enrolled physical
member and running build. From a verified live TLS connection, pass the
two socket addresses and the reviewed BIG-IP route domain to
`TcpTuple::from_sockets`. Pass the remaining inspection budget to the
management read.

```rust,ignore
let sampler = TmshSamples::pinned(tmsh_connection, enrolled_member);
let query = TcpTuple::from_sockets(live.local_addr(), live.peer_addr(), route_domain)?;
let sample = sampler.exact_tcp_connection(&Call::within(live.remaining()?), query)?;
```

All four client-side fields and the TCP protocol are sent as appliance-side
filters. The SDK reads the self-device base MAC and running build before and
after the query. A zero-record footer establishes absence for this query.
A unique row preserves the source after translation and the backend when
tmsh supplies them. A multi-row result is ambiguous. Missing footers,
unexpected rows, and replies outside the 64 KiB decoding limit return an
integrity error. The parser accepts the brief table's client and server
columns and record count. [F5 tmsh connection reference](https://clouddocs.f5.com/cli/tmsh-reference/v16/modules/sys/sys_connection.html)
· [F5 brief connection-table example](https://clouddocs.f5.com/ipsec-tsg/main/general_config.html)

### Attribute a TCP tuple to the active traffic-group member

For a floating listener, independently verify its virtual and virtual-address
binding and pass the associated traffic group, local CM device name and
complete reviewed peer set in a `TcpOwnerScope`. Use the live socket's
remaining time for the bounded read.

```rust,ignore
let sample = sampler.owned_tcp_connection(&Call::within(live.remaining()?), query, &scope)?;
```

The same protected management carrier brackets the exact tuple read with
per-group status and physical identity checks. Before and after the read,
the self-device stanza must bind the expected CM path to the enrolled base
MAC and running build. The full reported peer set must match the reviewed
set, with the local member active and all other members standby. Uncertain
ownership, a peer-set change or a transfer across the read withholds the
sample. A successful sample still reports whether the tuple was absent,
unique or ambiguous. Mirrored rows make that distinction important on
active/active pairs.

For this lower-level call, the caller verifies the configured listener
binding independently. The SDK loopback and recorded carrier fixtures check
the tuple and ownership contracts. Live use in Device Operations remains
to be verified.

### Verify the exact listener binding

`TmshSamples::listener_tcp_connection` adds exact reads of the named LTM
virtual server and virtual address before and after the tuple query. Supply
both full native names in a `TcpListenerScope`. Set `ownership` to
`TcpListenerOwnership::LocalOnly` for the system local-only group, or to
`Floating` with the reviewed CM member set for a floating group.

Both reads must confirm a TCP virtual with the requested port, an exact
host address, the expected traffic group and spanning disabled. The SDK
checks explicit route domains against the tuple and reads the partition
default when the configured address omits a domain. A floating address
also requires a unique active owner on both sides of the tuple read. The
local-only case checks the protected physical member and the configured
local-only binding. The fixture refuses drift in the binding and partition
default. [F5 virtual server reference](https://docs.f5.com/cli/tmsh-reference/16.0.0/modules/ltm/ltm_virtual/) ·
[F5 virtual address reference](https://docs.f5.com/cli/tmsh-reference/16.0.0/modules/ltm/ltm_virtual-address/) ·
[F5 partition reference](https://clouddocs.f5.com/cli/tmsh-reference/v16/modules/auth/auth_partition.html)

Use `bigip_control::tls::serving::observe_listener` to capture a verified
handshake and a unique TCP row while the same socket stays open. It derives
the client-side tuple from the socket endpoints and the reviewed route domain.
Protected management reads check the named listener, physical member and
ownership under the socket deadline and caller cancellation. The Node.js
driver and the C, C++, Go, Python, Ruby, Tcl, Swift, Java and Kotlin adaptors collect the
combined observation. The browser SDK verifies a host receipt against the same
reviewed scope.
[C collection](../../bindings/c/docs/index.md#attribute-a-live-tls-socket-to-a-native-listener)
· [C++ collection](../../bindings/cpp/docs/index.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Go collection](../../bindings/go/docs/reference/adaptor/index.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Python collection](../../bindings/python/docs/reference/adaptor/index.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Ruby collection](../../bindings/ruby/docs/adaptor.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Tcl collection](../../bindings/tcl/docs/reference/adaptor/index.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Swift collection](../../bindings/swift/docs/getting-started.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Java collection](../../bindings/java/docs/getting-started.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Kotlin collection](../../bindings/kotlin/docs/getting-started.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Node.js collection](../../bindings/js/README.md#attribute-a-live-tls-socket-to-a-native-listener)
· [Browser verification](../../bindings/wasm/README.md#attribute-a-verified-tls-socket-to-a-listener)

Rust collectors that already hold a verified socket can call
`tls::serving::attribute_listener` inside the existing inspection. This
lets a reviewed HTTP request and the protected TCP sample use the same
connection. Supply the reviewed listener and member scope. The collector
then verifies any additional selector evidence before releasing the result.

Account for address translation before BIG-IP and verify the selector
separately. Several virtuals can share an endpoint and differ by source or
ingress VLAN. The tuple alone cannot identify which virtual handled the socket.
The controlled fixture uses a real TLS socket with simulated management
replies. Actual TMOS response shapes and the Device Operations consumer
transition still need live qualification.

### Inspect configured TLS findings

The per-certificate projection preserves the position of each readable
certificate within its file and reports unread files. SSL profile findings
resolve settings from the profiles, their parents and any custom cipher
groups and rules in the view. Carry the view coverage when consuming these
findings. For independent serving evidence, use the listener observation.

[C](../../bindings/c/docs/index.md#inspect-configured-tls-findings)
· [C++](../../bindings/cpp/docs/index.md#inspect-configured-tls-findings)
· [Go](../../bindings/go/docs/reference/adaptor/index.md#inspect-configured-tls-findings)
· [Python](../../bindings/python/docs/reference/adaptor/index.md#inspect-configured-tls-findings)
· [Swift](../../bindings/swift/docs/getting-started.md#inspect-configured-tls-findings)
· [Java](../../bindings/java/docs/getting-started.md#inspect-configured-tls-findings)
· [Kotlin](../../bindings/kotlin/docs/getting-started.md#inspect-configured-tls-findings)
· [Ruby](../../bindings/ruby/docs/adaptor.md#inspect-configured-tls-findings)
· [Tcl](../../bindings/tcl/docs/reference/adaptor/adaptor.md#inspect-configured-tls-findings)
· [JavaScript](../../bindings/js/README.md#inspect-configured-tls-findings)
· [TypeScript](../../bindings/js/typescript.md#inspect-configured-tls-findings)
· [Wasm](../../bindings/wasm/README.md#inspect-configured-tls-findings)

### Read configured expiry

Use `bigip_control::tls::certificate_expiry_inventory` on each member's
certificate-file view. The Rust projection preserves the view authority, the
certificate inventory's coverage, and a typed expiry result per file. A known
expiry retains signed Unix seconds across native and browser targets. For a
bundle it reports the expiry on the file object. Per-certificate detail
remains available through `tls::certificates`. Require expiry for each file
under review independently of inventory coverage. Verify the served leaf
separately before completing a rollout.

## Ownership and evidence

Keep site policy, external endpoint provider clients, watches, scheduling,
queue names, cache retention, OpenTelemetry export, secret stores, S3 and UI
in the host or consumer. The SDK owns the types, scoped device operations and
evidence required to replace those components. Share configuration parsing
and archive fidelity through the existing sibling crates.

Record API presence, fixture conformance, installed consumer proof, live
qualification and scale evidence separately. Name the exact SDK and consumer
revisions, bindings and platforms. For live proof, include appliance build,
role, carrier and authority scope. Record unsupported cases explicitly.
Neither a green build nor a reference shim qualifies a public SDK path.

Start with bounded read-only inventory and live traffic, where the agent can
replace its current calls without changing device state. Work on native
binding parity in parallel when the underlying contract is stable. This
checklist does not release any lab, protected journal or final-audit gate.

## Provisioned audit and LTM log evidence

The Rust SDK exports [the log evidence reader](api/adaptor.md#read-audit-and-ltm-log-evidence)
for native newline-framed audit and LTM input. The tests replay the
[sanitized lab captures](https://github.com/bitwisecook/bigip-estate-reference/tree/b4acb30fd9877b065e311e4623ede6c2de361123/fixtures)
from BIG-IP 21.1.0.4 build 0.0.3. The reader keeps the identity of the
provisioned member, discards unneeded audit payloads, and emits explicit gaps
for interrupted streams and discarded oversized records. A successful audit
operation may produce both MCP and tmsh hints. Scope a fresh observation using
the exact pool key when present. A gap requires reconciliation of the affected
source even if no count of missed events is available.

The installed reference consumer still needs to adopt this API, qualify its
actual transport and reconnect behaviour, and verify rotation with scoped
rereads. C, C++, Go, Python, Node.js, Java, Kotlin, Swift, Ruby and Tcl expose
the reader in process. The portable Wasm reader parses bytes supplied by a
trusted host. All retain owned evidence after closing the reader. Live
host delivery and rotation still need qualification.

The [shared decoder crate](../../crates/log-evidence/Cargo.toml) builds from
a pinned SDK source checkout without sibling repositories. The adaptor uses
the same decoder and attaches device identity, receipt time and typed pool
keys. An independent Rust consumer can attach its own verified scope to the
decoder's records in process.

The [reference agent's log ingest](https://github.com/bitwisecook/bigip-agent/blob/1fe180cbed567f7b09c5e81fca5f479a3567228d/src/logs.rs)
still accepts mixed audit and LTM files over SSH and framed syslog input.
For adoption, bind each SDK reader to a verified member and a provisioned
native file before feeding bytes. Keep syslog framing in the host, including
octet counts, and carry malformed or discarded frames forward as gaps. Keep
the agent's node and DNS health, failover, and configuration load and save
signals available on their current paths. Verify that reconnect and rotation
trigger reconciliation before cached health or configuration can be reused.
