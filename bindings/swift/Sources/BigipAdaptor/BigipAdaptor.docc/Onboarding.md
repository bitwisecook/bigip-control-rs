# Device onboarding in Swift

Onboarding moves a device from first contact to a known configuration and
verified readiness for its role in the estate.

Use `Device.onboardingExtension()` to read the installed extension.
Review the scope with `Device.onboardingPreview(_:)` and the field changes
with `Device.onboardingChanges(_:)`. These calls are asynchronous and
return JSON. Use `Device.onboarding(reviewed:document:requestID:)` with a
versioned `SecretToken` to draft a checked device transaction. Drafting
sends no device request. Use `Device.onboardingTask(_:)` to check a task
by UUID.

The [device onboarding guide](https://bitwisecook.github.io/bigip-control-rs/docs/design/device-onboarding.html)
covers first contact, supported native setup and Declarative Onboarding.
It also shows the checks to complete before handing the device to an estate.
After those checks, see <doc:Estate> for placement and ownership.
