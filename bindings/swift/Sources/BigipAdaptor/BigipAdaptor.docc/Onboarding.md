# Device onboarding in Swift

Onboarding moves a device from first contact to a known configuration and
verified readiness for its role in the estate.

Await ``Device/onboardingExtension()`` to read the installed
``OnboardingExtension``. Use ``Device/onboardingPreview(_:)`` for the scope
and possible effects. ``OnboardingPreview`` distinguishes unknown history
from an empty one and reports if the inspection was refused. Await
``Device/onboardingChanges(_:)`` to review the native fields and their values.
``OnboardingChanges`` omits secret values.

Use ``Device/onboarding(reviewed:document:requestID:)`` with a versioned
`SecretToken` to draft a checked device transaction. Drafting sends no
device request. Await ``Device/onboardingTask(_:)`` to read the
``OnboardingTask`` for a UUID.

```swift
let task = try await device.onboardingTask(id)
switch task.state {
case .running: print("The task is still running")
case .succeeded: print("The engine reports success. Verify the device state.")
case .failed: print("The engine reports failure")
case .unknown, .unrecognised: print("There is no confirmed task result")
}
```

A task result can have no code or message ID. A reported rollback can be
incomplete. Read the device again before the readiness handoff.

The [device onboarding guide](https://bitwisecook.github.io/bigip-control-rs/docs/design/device-onboarding.html)
covers first contact, supported native setup and Declarative Onboarding.
It also shows the checks to complete before handing the device to an estate.
After those checks, see <doc:Estate> for placement and ownership.
