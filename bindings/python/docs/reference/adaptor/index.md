# Python managed adaptor

[Python manual](../../index.md) · [Adaptor quick start](../../adaptor.md)
[`Adaptor`](../../../../../python-api/api/bigip_control.Adaptor.html#bigip_control.Adaptor) · [`Device`](../../../../../python-api/api/bigip_control.Device.html#bigip_control.Device) · [Adaptor in the architecture](../../../../../docs/design/layers.md#the-adaptor)

## Choose the authority and its sources

The [adaptor](../../../../../docs/glossary.rst#term-Adaptor) provides the typed management interface above one or more [driver](../../../../../docs/glossary.rst#term-Driver) implementations. Connection and driver selection determine which observations and changes are available.

<a id="adaptor-diagram"></a>

<!-- diagram: linked control-layers -->

![The host calls an estate or application layer, which sends the checked plan through execution and the adaptor.](../../../../../docs/guides/control-layers.svg)

- [Observations](../../adaptor.md#observations)
- [REST driver](rest.md)
- [REST routes](rest.md#inspect-a-catalogued-route)
- [tmsh driver](ssh.md)
- [SCF, UCS and QKView](archive.md)
- [Managed object reference](../../../../../reference/python/objects/index.html)

## Inspect an onboarding declaration before connecting

Use [onboarding.parse](../../../../../python-api/api/bigip_control.document.onboarding.parse.html#bigip_control.document.onboarding.parse)
to inspect the declaration in memory. It returns a
[Document](../../../../../python-api/api/bigip_control.document.Document.html).
Read its [findings](../../../../../python-api/api/bigip_control.document.Document.html#bigip_control.document.Document.findings)
before using the generated object projections in a review.

<a id="python-onboarding-inspection-example"></a>

With the Python package installed, run the
[complete parser example](../../../examples/document/read_onboarding.py)
from the source root or unpacked manual. The example uses its own synthetic input.

```sh
python bindings/python/examples/document/read_onboarding.py
```

```text
/Common/internal-self uses VLAN 230
error: /Common/internal/tag (type)
```

The first declaration resolves the self IP's `internal` VLAN in the same
input. Its traffic group is a
[DeviceLink](../../../../../python-api/api/bigip_control.document.DeviceLink.html)
to a native object outside the input. The projected view has no observation
of that object. The example checks this with `NotLoadedError`. The second
declaration uses an invalid tag. Its error finding gives the field path and
rule. Neither parse reads or changes a device.

Follow [the onboarding design](../../../../../docs/design/device-onboarding.md#follow-the-declaration-into-native-objects)
and review the connected prerequisites before drafting an onboarding change.

## Find workload associations

Use `Estate.workload_associations` to find objects for a provider-qualified
workload or workloads for an authority-qualified key. Select a child key to
keep its parent in the query, for example when looking up a pool member.

```python
from bigip_control import Estate
from bigip_control.application.association import WorkloadId

report = Estate(adaptor).workload_associations(
    WorkloadId("registry", "checkout"), observe_registry, timeout=2
)
```

The resolver receives the exact selector and returns an attributed
`AssociationSource` for each consulted registry, naming rule or description
reader. The report retains the original selector, source revisions, partial
coverage and any ambiguity reasons. Multiple definite matches can coexist.
A partial source with no rows may lack a revision. The lookup grants no write
authority.

For asyncio, use `await AsyncEstate(async_adaptor).workload_associations(lookup,
observe_registry)`. A coroutine resolver runs on the event loop and an
ordinary callable runs on a worker. Cancellation of the lookup cancels a
pending coroutine and discards late results from an ordinary callable.
Resolver failures retain the original exception as their cause.

## Plan onboarding and workloads

`device.first_contact_password(current, replacement, request_id)` drafts an expired management
password replacement from two versioned tokens. Use a durable journal and
accept the irreversible step before submitting. Readback tests the replacement
credential through the same verified connection. Recovery probes the credential
again without resending the change.

`device.first_contact(current)` probes the REST driver's configured account
with a bootstrap password token. Await it on an `AsyncDevice`. The result holds
`active`, `expired`, or `unconfirmed`, and the HTTP status. It uses a verified
connection. A custom exchange must send the prepared Authorization header as
supplied.

`device.baseline_readiness()` reads the local MCP phase and the configuration,
licensing and provisioning flags. Await it on an `AsyncDevice`. Unknown values
are `None`. `configuration_ready` requires a running MCP phase and an affirmative
configuration readiness flag.

`device.license_status()` reads the licensed version, platform, end date and
service-check date through a protected live REST or tmsh carrier. Await it on
an `AsyncDevice`. Missing fields are `None` and the dates use the device's
format.

`device.network_settings("dns")` or `device.network_settings("ntp")` reads the
running management lists as `DnsSettings` or `NtpSettings` of
`bigip_control.baseline`. Await it on an `AsyncDevice`.
`device.network_baseline(DnsSettings(search=("example.net",)))` drafts
replacements of the supplied lists. An empty tuple clears the field. A list
that is `None` stays unmanaged.

`device.config_sync_group("/Common/edge")` reads one management endpoint's
view of a ConfigSync group through a protected tmsh carrier. The result is a
`ConfigSyncGroup` of `bigip_control.config_sync`, with the commit of each
device. To audit a known commit across the group, pass a
`ConfigSyncTarget(group, peers, expected)` to `Estate.audit_config_sync`. Each
endpoint must report the expected local device, group membership and revision.

`Estate.preview_config_sync(intent)` reviews a manual group push. The
`ConfigSyncIntent` contains `writer`, `previous` and `target`. The target supplies
`group`, the authority-to-device mapping in `peers`, and the writer commit
in `expected`. Apply with `Estate.apply_config_sync(request_id, intent,
accept_receiving_save=True)` after reviewing the preview. The push uses a
durable journal and a qualified software build. On an uncertain result,
call again with the same request ID and intent to observe convergence.
`Estate.config_sync_status(request_id)` reads the persisted record.

For an estate stage, set `tx.policy = "hold"` and attach the group to its
writer with `tx.sync_group(writer, before, accept_receiving_save=True)`.
The `before` target contains the group path, the peer authority-to-device map,
and the reviewed prior revision in `expected`. Supply `traffic_group` for
a sync-failover group. `tx.preview_sync_groups()` reads the prior group
evidence. The estate reserves the whole group through its shared journal,
and the later traffic switch waits for peer convergence and serving
readiness. Use `Estate.recover()` after an interrupted release and inspect
`Estate.status(id).config_sync` for the group's recorded evidence.

A revert stops when another writer changed the device after the switch. The
stage then stays `decided` and keeps its devices reserved. Call
`Estate.recover()` once more, read each device and decide which value is
right. Then `Estate.close(id, actor="dana", reason="keep the new ratio")` ends
the stage as `partial`. It changes no value on a device, and
`Estate.status(id).closed` gives the actor, the reason and the time. It raises
`ConflictError` while a push of the stage has no known result, or a run of a
decided stage. A stage without a decision can end while a device does not
answer: the message of `first_failure` then names that device, and each device
that keeps a change, with the objects.

`device.software_inventory()` reads staged ISO images and boot volume status
through tmsh, as a `SoftwareInventory`. Await it on an `AsyncDevice`.
`device.software_install(image, sha256, volume, request_id)` drafts an install
on the inactive volume. Use a qualified route and durable journal to apply.
Booting the target volume is a separate operation.

`device.provisioning(module, level, request_id)` drafts a device provisioning
change. `device.onboarding(reviewed, document, request_id)` takes reviewed DO
JSON and a versioned `SecretToken` for the document.

`device.extension_package(action, package, request_id=...)` drafts
`install` or `uninstall` for a device extension RPM by its exact identity
without `.rpm`.

`device.extension_upgrade(previous, replacement, request_id=...)` drafts
replacement of the reviewed installed identity with a staged RPM of the
same name and architecture.

Give the `sha256` keyword argument for an install or upgrade that will be
submitted. The device reads the staged RPM digest before the package task is
sent.

`device.workload(document, placement=roles, request_id=...)` compiles a native
YAML or JSON workload for the device. The document supplies the owner and the
resources to manage or read. Placement maps roles to authorities.

`device.workload_status(document, placement=roles)` reads the state of each
object and entry that the workload writes. An `ObjectStatus` has a `key` and a
`state`: `available`, `offline`, `absent` or `unknown`. `no_status` tells why a
state is unknown. `availability`, `enabled` and `reason` have the words of the
device. The read changes no run. `AsyncDevice` has the same method, awaited.

`device.declared_workload(document, owner=owner, request_id=...)` drafts
a Declarative API workload from JSON. Its application path comes from the
declaration and the baseline determines whether to create or replace it. Open
the adaptor with a durable journal and supply a stable request ID for
recovery. Call `tx.load()` and review `tx.preview()` before `tx.commit()`.
Inspect `outcome.committed` and `outcome.run` after the call. The same flow
is available with `AsyncDevice` and awaited load and commit methods.

`device.declared_retirement("/P/shop", owner=owner, request_id=...)` drafts
retirement of one Declarative API application. Load and review the transaction
preview, then call `tx.accept_irreversible()` before committing. The same
method returns an async transaction on `AsyncDevice`.

`device.iapp_creation(name, template=(path, generation), parameters=token,
owner=owner)` drafts creation of a classic iApp from a reviewed template and
a versioned parameter reference. `tx.preview().warnings` lists what the plan
cannot check and the program should, each with `code`, `target` and `reason`.
A warning blocks nothing.

`device.iapp_reconfiguration(name, template=(path, generation), parameters=token,
owner=owner)` reruns the reviewed template of an existing service. Readback
identifies the acknowledged service generation and gives partial audit evidence.

`device.iapp_retirement(name, owner=owner, request_id=...)` drafts
irreversible retirement of the named service. The preview includes its folder.

`device.iapps_lx_creation(name, template=(uuid, generation), inputs=token,
owner=owner)` drafts a new unbound block. The versioned input reference
supplies a mapping from input IDs to values. The acknowledged UUID is
available in the run outcome audit after confirmation.

`device.iapps_lx_input_update(block_id, inputs=token, owner=owner)` drafts
replacement of the protected inputs of an existing block. The versioned
reference supplies the complete input mapping at qualified submission.

`device.iapps_lx_lifecycle(block_id, action="activate", owner=owner)` drafts
one transition of an existing iApps LX workload. The recognised actions are
`activate`, `deactivate` and `delete`.

The sync and async device methods both make drafts without I/O. Their
transactions use the usual load, preview, qualification and recovery methods.

### Review an onboarding deployment

These reads change nothing, and their results have no secret value. Await them on
an `AsyncDevice`.

- `device.onboarding_extension()` gives the version and the schema range of the
  installed extension. A device without it raises `NotFoundError`.
- `device.onboarding_preview(document)` gives the scope of a deployment.
  `possible_restores` is `None` if the last declaration is not known.
- `device.onboarding_changes(document)` gives `now` and `after` for each native
  field that the declaration sets.
- `device.onboarding_task(id)` gives one observation of a task.

```python
# Show each entry that the deployment removes, makes or changes outside the declaration.
for effect in device.onboarding_preview(document).side_effects:
    print(effect)
# Show what the declaration does to each native field.
for change in device.onboarding_changes(document).fields:
    print(change.key, change.field, change.effect)
```

## Deploy an AS3 tenant or an application of FAST

`device.as3_workload` plans one tenant of an AS3 declaration as a transaction. The
declaration is JSON text. AS3 owns the full partition of the tenant, and deletes each
object that is there and not in the declaration. Call `compare` before the preview:
only a comparison on the device shows what AS3 changes.

```python
# Make a transaction for the tenant. This step does not use the device.
change = device.as3_workload(declaration, "Shop", owner="example-shop")

# Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
change.compare()
for review in change.tenant_reviews:
    print(*review.changes, sep="\n")
```

`AsyncDevice` has the same calls.
For FAST, `device.fast_render` renders a template, and `device.fast_workload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](../../../examples/adaptor/as3_tenant.py) has all the steps. The
[guide](../../../../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read device statistics

Call `device.statistics(view, kind)` or await the same method on an async
device. The result keeps the view, samples by object key, and diagnostics
for unmatched rows and refused fields. A sample with unknown timing or
counter epoch gives `None` for those properties. Include a
`TmctlDriver` over a shell connection alongside REST or tmsh to allow tmctl
in the ordered selection.

## Inspect configured TLS findings

Load `sys/file/ssl-cert`, both SSL profile kinds and any custom cipher groups
and rules the profiles depend on. These calls use the loaded view without
device requests. A certificate file can contain multiple entries. An SCF
can name a file while leaving its certificate details unread.

Pass the loaded view to `bigip_control.tls.certificate_findings` and
`bigip_control.tls.ssl_profile_findings`. Results are immutable Python values.
`post_quantum_groups` is `None` if unresolved and an empty tuple when no group
is usable.

## Read configured certificate expiry

Load the certificate file kind, then project its expiry inventory in memory.
The same function accepts views from the synchronous or asynchronous adaptor.

```python
from bigip_control.model.sys import FileSslCert
from bigip_control.tls import certificate_expiry_inventory

view = device.load(FileSslCert, whole=True, partial=True)
inventory = certificate_expiry_inventory(view)
for row in inventory.files:
    print(row.key.name, row.expires_unix_ns, row.unavailable)
```

The report keeps authority, optional observation time, coverage, and any source
refusal. Check `complete` before interpreting an empty report as absence.
A configured file may have no usable expiry even when the kind was read in full.
Timestamps are signed Unix nanoseconds. The projection uses file-level
metadata, including any expiry reported for a bundle.

## Read an exact TCP connection

Use the native tmsh driver from a protected management connection. Supply
the enrolled physical member, TMOS version and build as a
`bigip_control.profile.DeviceIdentity`, and give both literal endpoints
with an explicit route domain and port.

```python
from bigip_control import Endpoint
from bigip_control.adaptor.tcp import TCPListenerScope, TCPTuple, listener_tcp_connection

# Name the two ends of one connection. `%0` is the route domain.
query = TCPTuple(Endpoint.parse("192.0.2.1%0:51000"), Endpoint.parse("192.0.2.2%0:443"))
# Find it in the connection table of the device, and only at this virtual server.
sample = listener_tcp_connection(
    driver,
    enrolled,
    query,
    TCPListenerScope("/Common/checkout", "/Common/192.0.2.2"),
    providers=providers,
    timeout=3.0,
)
```

`exact_tcp_connection` verifies the device identity around the read.
`owned_tcp_connection` also verifies the reviewed floating group.
`listener_tcp_connection` verifies the exact virtual and virtual-address
binding before and after the read. Include a `TCPOwnerScope` to check a
named listener in a floating group. An omitted owner selects the system
local-only traffic group.

The sample's match distinguishes absence, one row and ambiguity. A unique
row preserves its reported endpoints, including separately optional server
endpoints and route domains. The sample owns its values and records the
observation time as exact Unix nanoseconds. Refused reads raise a typed
SDK error. The optional timeout is the synchronous wait limit in seconds.

[Native Python fixture client](../../../tests/adaptor/test_tcp_evidence.py) ·
[Listener binding contract](../../../../../docs/design/agent-sdk-acceptance.md#verify-the-exact-listener-binding)

## Attribute a live TLS socket to a native listener

Call `observe_tls_listener` with the protected management driver, enrolled
physical member and exact listener paths. The verified socket stays open
through the TCP query and the surrounding identity and listener checks.
The same timeout bounds the handshake and management reads.

```python
from datetime import timedelta
from bigip_control.adaptor.tcp import TCPListenerScope, observe_tls_listener
from bigip_control.transport.tls import SniMode

# Do a TLS handshake, and find the same connection on the device while it is open.
observation = observe_tls_listener(
    driver,
    enrolled,
    TCPListenerScope("/Common/checkout", "/Common/192.0.2.2"),
    endpoint="192.0.2.2:443",
    verification_name="checkout.example",
    sni=SniMode.SEND,
    ca_pem=serving_ca_pem,
    timeout=timedelta(seconds=3),
    route_domain=0,
    providers=providers,
)
print(observation.handshake.verified_name, observation.sample.connection)
```

The result owns its TLS leaf, actual socket addresses and unique TCP row.
Use `SniMode.OMIT` to exercise the default profile and keep an explicit
verification name. Include the reviewed owner scope for a floating address.
An absent or ambiguous tuple raises `IntegrityError`. Verify application
selection separately if several virtuals use the same endpoint.

## Verify a fleet TLS rollout

Use `bigip_control.tls_rollout.verify_rollout` with the reviewed issuance,
fresh configuration readback and independent TLS receipts. Paths identify
physical members and qualified virtual servers. The default profile can
be tested without SNI while the handshake still verifies the expected
name and trust policy.

```python
from bigip_control.tls_rollout import verify_rollout

report = verify_rollout(approval, inventory, proofs, now_unix_seconds)
if report.complete:
    # Every approved path has matching configuration and handshake evidence.
    record_verified_rollout(report)
```

The function runs in the native extension and makes no requests. Holds are
returned in `scope_holds` and `selections`. Malformed native input raises
`InvalidError`. Observation times are whole Unix seconds, and all report
data is owned by immutable Python values.

[Fleet evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#reconcile-the-fleet-tls-rollout)

## Probe an application over HTTP

Call `observe()` from `bigip_control.transport.http_probe` with a literal socket
address, the application's authority, and a reviewed scope.

```python
from datetime import timedelta
from bigip_control.transport.http_probe import Protocol, Request, observe

# Send one request to this address, and make sure that the certificate has this name.
evidence = observe(Request(
    endpoint="192.0.2.10:443", authority="checkout.example",
    vantage="support-eu1", scope_revision="checkout-v2",
    resource="/health", protocol=Protocol.HTTP3,
    timeout=timedelta(seconds=2),
))
# Show the status, the address that answered, and the time to the headers in nanoseconds.
print(evidence.status, evidence.peer, evidence.headers_elapsed_ns)
```

The default TLS policy verifies against public Web PKI roots. Use `TLS` with an
exclusive CA bundle for private trust and an optional exact leaf fingerprint.
Results are immutable and include the actual peer, protocol, allowable headers
and complete-header timing. Failure raises a typed SDK error. The bounded call
releases the interpreter lock while it waits. HTTP/3 failure never opens a TCP
connection.

## Probe a serving TLS listener

```python
from datetime import timedelta
from bigip_control.transport.tls import SniMode, probe_handshake

# Do a TLS handshake without a server name. The device then gives its default certificate.
evidence = probe_handshake(
    endpoint,
    verification_name="checkout.example",
    sni=SniMode.OMIT,
    ca_pem=ca_pem,
    timeout=timedelta(seconds=3),
)
```

The endpoint is a literal socket address with port. Choose `SniMode.SEND`
for a named listener path or `SniMode.OMIT` for the default-profile path.
Both verify the DNS name against the explicit PEM trust roots. The immutable
observation owns the leaf DER, trust-root-set fingerprint and connection
start time in Unix nanoseconds. Attribute the physical serving member
independently when the endpoint is shared.

The probe uses the in-process native extension and sends no application data.
A refused certificate raises `IntegrityError` and a stalled TLS handshake
raises `DeadlineError`.

[Serving evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Collect a fleet TLS receipt

For a fleet rollout receipt, call `bigip_control.tls_rollout.observe_serving`
with the reviewed rollout, path, enrolled literal endpoint and a synchronous
callback. The callback receives a `TLSConnection` and returns
`Attribution(member=..., selector_digest=...)` from independent appliance reads.
Use `serving_trust_revision(ca_pem)` when recording the approved trust roots.
Pass the returned `HandshakeProof` and a separate configuration read to
`verify_rollout`. An unknown member or selector remains unknown in the receipt.

## Inspect a verified TLS connection

Use `inspect_handshake` to match the verified leaf to the exact TCP flow
while the socket is still open. The callback receives the actual local
and peer addresses and a copy of the handshake evidence.

```python
from bigip_control import Endpoint
from bigip_control.adaptor.tcp import TCPMatch, TCPTuple, exact_tcp_connection
from bigip_control.transport.tls import SniMode, TLSConnection, inspect_handshake


def inspect_connection(conn: TLSConnection):
    # The reviewed BIG-IP route domain comes from device configuration.
    def endpoint_at(address):
        host = f"{address.ip}%{route_domain}"
        literal = f"[{host}]:{address.port}" if address.ip.version == 6 else f"{host}:{address.port}"
        return Endpoint.parse(literal)

    query = TCPTuple(endpoint_at(conn.local), endpoint_at(conn.peer))
    sample = exact_tcp_connection(
        driver, expected_member, query, providers=providers,
        timeout=conn.remaining().total_seconds(),
    )
    if sample.match is not TCPMatch.UNIQUE:
        raise RuntimeError(f"Expected a unique flow, got {sample.match}")
    return sample


observation, flow = inspect_handshake(
    listener, inspect_connection, verification_name="checkout.example",
    sni=SniMode.SEND, ca_pem=ca_pem, timeout=timeout,
)
```

The example requires independently established physical member identity and a
direct path whose client-side tuple agrees with the device's view. An IPv6
socket's `scope_id` identifies an interface. The device's routing configuration
supplies the BIG-IP route domain.

Use `read`, `write`, and `flush` to send reviewed application data over the
same verified connection. Check the returned byte count after each write and
use `remaining()` to limit external lookups. The connection closes when the
call ends, including after a callback exception. Keep application I/O on the
callback thread and use a synchronous callback.

[Serving evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Stream a verified encrypted UCS

Construct an `EncryptedUCSRequest` with the reviewed physical member ID,
TMOS version and build, and the acknowledged archive's basename, size
and SHA-256 digest. Supply a private binary writer and a byte ceiling.

```python
with private_staging.open("wb") as output:
    receipt = device.download_encrypted_ucs(request, output, max_bytes=archive_budget)

# Publish the private staging file only after the call and close succeed.
```

With `AsyncDevice`, await `download_encrypted_ucs` before closing the staging
file. Cancellation waits for the active write to finish, then stops the
transfer. Use bounded writer I/O because neither cancellation nor the transfer
timeout can interrupt writer code already running. A writer must return the
number of bytes it accepted and provide a `flush()` method. Keep staging
private until success and discard it after any error.

The [Adaptor transfer
contract](../../../../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs)
describes the verified REST route and transfer checks.
