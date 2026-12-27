# Device onboarding in Swift

Onboarding moves a device from first contact to a known configuration and
verified readiness for its role in the estate.

Swift can open a connection to a managed device, load objects and use
``Transaction`` for supported native edits. The Swift package has no
onboarding workflow for a new appliance or Declarative Onboarding operation.

The [device onboarding guide](https://bitwisecook.github.io/bigip-control-rs/docs/design/device-onboarding.html)
covers first contact, supported native setup and Declarative Onboarding.
It also shows the checks to complete before handing the device to an estate.
After those checks, see <doc:Estate> for placement and ownership.
