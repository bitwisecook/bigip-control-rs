# Review Declarative Onboarding in Java

[Java manual](index.md) · [Device onboarding design](../../../docs/design/device-onboarding.md#configure-the-device-with-declarative-onboarding) · [Errors and recovery](errors.md)

<a id="do-device-flow"></a>

[![Review onboarding effects before a device is ready for an estate.](../../../docs/design/diagrams/device-onboarding-flow.svg)](../../../docs/design/device-onboarding.md#follow-onboarding-to-estate-readiness)

## Read the device and review the scope

Use [`Device`](../../../java-api/io/github/bitwisecook/bigip/adaptor/Device.html#onboardingExtension()) to
read the installed Declarative Onboarding (DO) extension and its schema range.
A device without DO raises `NotFoundException`.
Read the scope with `onboardingPreview` and the field comparison with
`onboardingChanges`. DO can remove or restore settings that the declaration
omits. Use both reports and check the coverage before you submit a change.

```java
var extension = device.onboardingExtension();
var scope = device.onboardingPreview(reviewedJson);
for (var effect : scope.sideEffects()) {
    // The effect is a sealed type, so a switch can use the fields of each case.
    if (effect instanceof OnboardingPreview.SideEffect.Remove removed) {
        System.out.println("removes " + removed.className() + " " + removed.name());
    }
}
for (var change : device.onboardingChanges(reviewedJson).fields()) {
    System.out.println(change.field() + ": " + change.effect());
}
```

These calls block while the device answers. [`AsyncDevice`](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncDevice.html#onboardingPreview(java.lang.String))
returns a `BigipFuture` for each read. Neither form submits a task.

## Draft a checked deployment

Use a `SecretToken` with a version to identify the exact deployment document.
Configure the adaptor's secret resolver to supply that version. Drafting
records the reviewed scope and the token reference locally. It makes no device request.

```java
var document = SecretToken.named("onboarding-document").withVersion("v1");
try (var draft = device.onboardingDeployment(reviewedJson, document, "reviewed-do")) {
    System.out.println(draft.requestId());
}
```

The example prints `reviewed-do` and admits no run. In a separate checked execution,
use `submit` and retain the run ID. If an admitted run has an uncertain outcome,
reopen the same run. Use `onboardingTask` with a DO task UUID to read one observation
from the device. The DO task UUID and the SDK run ID identify different records.

## Run the fixture

Run [OnboardingTest.java](../test/adaptor/OnboardingTest.java) with the matching
Java SDK JAR and JNI library in `SDK`. The program uses a canned exchange and goes
through the public JNI API. It checks the extension, the named task, the scope and
the observed and desired VLAN MTU. It also checks that invalid inputs and the local
draft send no requests.

```bash
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea \
  -Djava.library.path="$SDK" -cp "$SDK/bigip-control-0.1.0.jar" \
  bindings/java/test/adaptor/OnboardingTest.java
```
