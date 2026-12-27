# Set up a BIG-IP device

Device onboarding prepares an authority to receive workloads. An application
uses the resulting network, provisioning and trust. The application does not
own these device settings.

[Device baseline](layers.md#baseline) · [Estate definition](estate-definition.md) ·
[Execution contracts](execution-contracts.md) · [Error and recovery rules](errors.md)

<a id="device-onboarding-flow"></a>

## Follow onboarding to estate readiness

<figure>
<object data="diagrams/device-onboarding-flow.svg" type="image/svg+xml" style="display:block;width:100%;max-width:38rem;height:auto" aria-label="Linked diagram of device onboarding to estate readiness">
<p><a href="diagrams/device-onboarding-flow.svg">Open the linked onboarding diagram</a>.</p>
</object>
<figcaption>Verify native settings and operation-specific readiness before the estate handoff. Keep the scope on hold while the original run remains in doubt.</figcaption>
</figure>

[Play or step through onboarding](diagrams/onboarding-timeline.html) ·
[Open the linked diagram](diagrams/device-onboarding-flow.svg) · [Diagram source](diagrams/device-onboarding-flow.dot) ·
[Verify the handoff evidence](#verify-the-evidence-for-handoff) ·
[Preview and qualification](execution-timelines.md#preview-and-qualification) ·
[Admission and commit](execution-timelines.md#admit-and-commit) ·
[Recover an uncertain result](execution-timelines.md#recover-an-uncertain-result)

## Establish first contact

Start with a running BIG-IP and a management endpoint. Set up trust for that
endpoint before you supply a credential. Use the reviewed device certificate
or an approved certificate authority. Confirm the physical member and running
software. Give each member its own management endpoint in an HA estate.

Use a durable journal for changes. Record the request ID before execution.
Use versioned references and a secret resolver for protected inputs. If the
credential has expired, review the first-contact password change and check the
replacement credential before the next operation.

## Configure the device with native operations

| Step | What to set or inspect | What to verify |
| --- | --- | --- |
| First contact | Check the management credential and peer identity. | The endpoint responds with the expected identity. Replace an expired password through the checked first-contact operation. |
| Readiness and licence | Read configuration, licence and provisioning readiness. Read the running licence report separately. | The evidence covers the next operation. A missing result stays unknown. Use a reviewed offline licence procedure for an isolated device. |
| Software and provisioning | Inspect volumes and staged images. Select the required modules and levels. | Review the target, expected restart or reboot and effect on access. Read the running release and module levels after each change. |
| Management and network | Set DNS and NTP. Add the required VLANs, self IPs and routes. | Check the management path before the change. Read back the exact lists and objects after the change. Preserve routes needed for management. |
| Trust and HA | Read both members. Define the trust, device group and traffic groups. | Verify each member separately. Check the designated ConfigSync writer, receiving peer revisions and active-member state. |

### Check the local configuration gate

Read the device identity and [baseline](../glossary.rst#term-Baseline).
`BaselineReadiness.configuration_ready` requires MCP to report `running`
and configuration readiness to be true. `None` on a readiness field means
the device did not give a known value. For a licensed module, also read the
running licence and check the module and its dependent services. The
readiness field called `license` only describes whether the device can
process licensing commands.

### Review a proposed native change

For example, to replace the management DNS list, read the current values
with `network_settings("dns")`. Save those values with the approved rollback
point. Pass the intended list to `network_baseline()`. This constructs a
transaction without sending a change. Load the transaction, inspect its
preview and qualify it against the current device. Inspect the complete
proposed list. Submit it only when its effect and authority match your
intent. Use a fresh read of the same list to check the result.

With a Python `Device`, the device reads and transaction load, qualification
and submission are blocking. On `AsyncDevice` and `AsyncTransaction`, await
those operations. Both forms construct the transaction and inspect its
local preview synchronously. An interrupted wait can leave an admitted run
active. Use its recorded request ID to [recover the run](execution-timelines.md#recover-an-uncertain-result).

[Python device operations](../../python-api/api/bigip_control.Device.html#bigip_control.Device.network_baseline) ·
[Python async device operations](../../python-api/api/bigip_control.AsyncDevice.html#bigip_control.AsyncDevice.network_settings)

The [native onboarding acceptance checks](../plan.md#device-onboarding-and-baseline)
identify which operations have fixture evidence and which have device
qualification. A preview can describe a change that the current binding or
capability cannot apply.

<a id="native-dns-preview-fixture"></a>

### Preview a DNS search-list change offline

Run this fixture with the Python binding installed. Use the root of the
checkout or the unpacked Python manual.

```sh
python bindings/python/examples/adaptor/preview_dns_baseline.py
```

The fixture reads a DNS search list that contains `old.example` and
proposes an empty list. The request ID is `fixture-dns-preview`. The draft
holds the ID before any run is admitted. `load()` reads the baseline and
software version. `preview()` reports one unit for
`device.management.dns.search` and warns that a DNS change can interrupt
management name resolution. The final line reports three fixture reads and
no admitted run. The local exchange replies to read commands in the tmsh
REST envelope. It opens no connection or shell.

The exercise ends at preview. Qualify against the connected device and
review the warning before you submit any real change.

[Download the fixture](../../bindings/python/examples/adaptor/preview_dns_baseline.py) ·
[Build the draft](../../python-api/api/bigip_control.Device.html#bigip_control.Device.network_baseline) ·
[Load the baseline](../../python-api/api/bigip_control.Transaction.html#bigip_control.Transaction.load) ·
[Read the preview](../../python-api/api/bigip_control.Transaction.html#bigip_control.Transaction.preview) ·
[When a run is admitted](async-calls.md#run-admission-and-caller-waits)

<a id="native-dns-preview-source"></a>

<details>
<summary>Complete Python DNS preview fixture</summary>

<!-- example: source bindings/python/examples/adaptor/preview_dns_baseline.py -->

</details>

## Configure the device with Declarative Onboarding

Verify the installed DO version and supported schema before you build the
declaration. If installation is needed, stage the reviewed RPM and verify its
digest. Use a checked extension package operation. Keep the guest isolated
where the environment requires isolation.

Review the full declaration and the device classes it owns. Compare it with
the current configuration. DO can remove or reset settings that the
declaration omits. Inspect those effects before approval. In Python,
`Device.onboarding(reviewed, document, request_id)` takes the reviewed input
and a versioned secret reference for the protected document.

Keep the journal for the original appliance, build and attempt. After
submission, record the returned task ID. Check that task and then read back the
affected native settings. When a reply is lost and the task ID is unknown,
keep the run in doubt. Do not send a second declaration to discover whether
the first one worked.

### Follow the declaration into native objects

The offline examples show how a VLAN and self IP in a declaration project
into native objects. Follow the self IP's VLAN link within the document.
Treat a reference to an external object as a link to inspect on the target.
The projection does not prove that the linked object is loaded or exists.

[Python inspection and runnable example](../../bindings/python/docs/reference/adaptor/index.md#inspect-an-onboarding-declaration-before-connecting) ·
[JavaScript parser example](../../bindings/js/examples/document/onboarding.mjs) ·
[TypeScript parser example](../../bindings/js/examples/document/onboarding.mts)

### Review refusals before connecting

A declaration that supplies one VLAN can remove other VLANs. A VLAN added
by another writer between preview and execution can invalidate the scoped
review. If the task fails, inspect the task and affected objects. If the
task reports that it rolled back, compare fresh observations with the
original baseline before deciding what to do next.

The [DO execution tests](../../crates/control/tests/onboarding.rs) cover these
cases, task settlement and lost replies. Check the
[qualification record](../plan.md#device-onboarding-and-baseline) before
using a write on a connected appliance.

## Hand a ready device to the estate

### Verify the evidence for handoff

Recheck the member and management authority from first contact. Verify the
expected running build for the operation. Use the original run's result to
decide which evidence is still needed.

| Current evidence | Next decision |
| --- | --- |
| Native preview or DO advisory | Review the proposed effects against the current baseline. Qualify the operation before submission. The [native DNS exercise](#native-dns-preview-fixture) and [DO declaration inspection](#follow-the-declaration-into-native-objects) end at this review boundary. |
| Native provisioning submitted | Confirm the intended module level, MCP `running`, and both configuration and provisioning readiness. If the acknowledgement was lost, those reads can settle the original run as `satisfied`. Record the verified settings before handing off. |
| Successful named DO task | A DO run can be `committed` with an `incomplete` native audit. Read back the specific settings and services that the estate step needs on that member. |
| DO task ID missing or outcome still in doubt | Keep the execution scope held. Reopen the original run on the same appliance and build. Poll the task ID from the receipt when available. For a reported rollback, compare fresh observations with the original baseline. |

See the [onboarding evidence and fixtures](acceptance-evidence.md#accept-interrupted-onboarding-evidence)
for the exact recovery conditions. Check the
[requirements of the selected workload](../guides/binding-workflows.md#give-the-estate-evidence-for-the-selected-workload)
before you admit its stage.

Record the authority names, roles, management endpoints and topology. Use
[the estate definition](estate-definition.md) to express placement and HA.
Use the separate workload path to deploy the
[application](application-schema.md). A readiness check is evidence for a
specific operation and point in time. Refresh it before a change that relies
on it.
