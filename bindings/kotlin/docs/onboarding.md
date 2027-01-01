# Review Declarative Onboarding in Kotlin

[Kotlin manual](../README.md) · [Device onboarding design](../../../docs/design/device-onboarding.md#configure-the-device-with-declarative-onboarding) · [Errors and recovery](errors-and-recovery.md)

<a id="do-device-flow"></a>

[![Review onboarding effects before a device is ready for an estate.](../../../docs/design/diagrams/device-onboarding-flow.svg)](../../../docs/design/device-onboarding.md#follow-onboarding-to-estate-readiness)

## Read the device and review the scope

Call [`onboardingExtension`](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-device/onboarding-extension.html),
`onboardingPreview` and `onboardingChanges` from a coroutine.
The calls suspend while the device answers. The preview reports the deployment
scope and possible effects on omitted settings. The comparison reports the
observed and desired values of mapped fields, without secret values.
Neither call submits a task.

```kotlin
val extension = device.onboardingExtension()
val scope = device.onboardingPreview(reviewedJson)
for (effect in scope.sideEffects()) {
    // The effect is a sealed type, so `when` can use the fields of each case.
    if (effect is OnboardingPreview.SideEffect.Remove) println("removes ${effect.className} ${effect.name}")
}
for (change in device.onboardingChanges(reviewedJson).fields()) {
    println("${change.field}: ${change.effect()}")
}
```

## Draft a checked deployment

Once you review the scope, pass a versioned `SecretToken` and a request ID to
[`onboardingDeployment`](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-device/onboarding-deployment.html).
The adaptor's secret resolver supplies the selected document during checked
execution. Creating the draft is synchronous and does no I/O.

```kotlin
val document = SecretToken.named("onboarding-document").withVersion("v1")
device.onboardingDeployment(reviewedJson, document, "reviewed-do").use { draft ->
    println(draft.requestId)
    check(draft.run == null)
}
```

This prints `reviewed-do`. If you submit a checked change later, retain the
SDK run ID. If your wait stops after admission, reopen the same run to continue
it. Use `onboardingTask` with a DO task UUID to read the task on this device.

## Run the fixture

[OnboardingTest.kt](../test/adaptor/OnboardingTest.kt) verifies the suspending
extension read and checks that an invalid task ID and a local draft do not send
requests. It uses a canned exchange in the same process.

Set `SDK` to the directory of the matching SDK JARs and JNI library. Set
`COROUTINES` to `kotlinx-coroutines-core-jvm.jar` from your Kotlin installation.

```bash
cp="$SDK/bigip-control-0.1.0.jar:$SDK/bigip-control-0.1.0-kotlin.jar:$COROUTINES"
kotlinc -jvm-target 21 -include-runtime -cp "$cp" -d onboarding-fixture.jar \
  bindings/kotlin/test/adaptor/OnboardingTest.kt
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$SDK" \
  -cp "$cp:onboarding-fixture.jar" OnboardingTestKt
```
