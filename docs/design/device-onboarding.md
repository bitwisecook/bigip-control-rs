# Set up a BIG-IP device

Device onboarding prepares an authority to receive workloads. An application
uses the resulting network, provisioning and trust. The application does not
own these device settings.

[Device baseline](layers.md#baseline) · [Estate definition](estate-definition.md) ·
[Execution contracts](execution-contracts.md) · [Error and recovery rules](errors.md)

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

In Python, `Device.baseline_readiness()` and `Device.license_status()` are
reads. Methods such as `Device.provisioning()` and
`Device.network_baseline()` return drafts. Load the draft, review its
`preview()` and qualify it against the current device. Submit only when the
effect and scope are acceptable. Reopen the same recorded run after an
uncertain result.

The [native onboarding acceptance checks](../plan.md#device-onboarding-and-baseline)
identify which operations have fixture evidence and which have device
qualification. A preview can describe a change that the current binding or
capability cannot apply.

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

The [onboarding parser example](../../bindings/python/examples/document/read_onboarding.py)
reads a DO document without device access. The
[DO execution tests](../../crates/control/tests/onboarding.rs) cover task
settlement, omission effects, competing changes and lost replies. Check the
[qualification record](../plan.md#device-onboarding-and-baseline) before
using a write on a connected appliance.

## Hand a ready device to the estate

Record the authority names, roles, management endpoints and topology. Use
[the estate definition](estate-definition.md) to express placement and HA.
Use the separate workload path to deploy the
[application](application-schema.md). A readiness check is evidence for a
specific operation and point in time. Refresh it before a change that relies
on it.
