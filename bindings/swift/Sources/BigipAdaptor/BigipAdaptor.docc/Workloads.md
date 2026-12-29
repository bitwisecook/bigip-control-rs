# Workloads in Swift

A workload describes the configuration that an application needs and how
the planner places it on managed devices.

For native BIG-IP resources, Swift can read a device into a view and draft a
checked change to typed objects. See <doc:GettingStarted> for a pool example.
Use `Device.workload(_:placement:requestID:)` to compile a native workload
for one authority. The placement maps workload roles to authority names.
Use the draft's preview before admission. Await
``Device/workloadStatus(_:placement:)`` to get a ``WorkloadObjectStatus``
for each reported object. The object can be absent, or its status can be
unknown. `noStatus` gives the reason when the device did not prove a state.

```swift
let objects = try await device.workloadStatus(document, placement: roles)
for object in objects where object.state == .unknown {
    print(object.object, object.noStatus ?? "No evidence")
}
```

Use `BigipApplication.ReleasePlan` for offline release planning and
`BigipEstate.CheckedEstate` for checked device stages.

Use `Device.iappCreation(_:template:generation:parameters:owner:requestID:)`
or `Device.iappsLXCreation(_:templateID:generation:inputs:owner:requestID:)`
to draft those workload types. Each takes a reviewed template and a
versioned secret token for the inputs. The draft admits no run.

## Review an AS3 tenant

Pass the ADC declaration, exact tenant name and explicit workload owner to
`Device.as3Workload(_:tenant:owner:requestID:)`. Drafting is local. AS3 owns
the whole tenant partition and can delete objects that the declaration omits.

```swift
let draft = try device.as3Workload(declaration, tenant: "Shop", owner: "payments")
try await draft.compare()
let proposal = try draft.preview()
```

Comparison requires write permission. AS3 can create temporary objects and
record the comparison on the device. Inspect the preview and qualify the
draft before submitting it through a configured journal.

The [application schema](https://bitwisecook.github.io/bigip-control-rs/docs/design/application-schema.html)
describes the application document and its resource shapes.
The [checkout workload](https://bitwisecook.github.io/bigip-control-rs/docs/design/checkout-workload.html)
links the application to its LTM and DNS objects.
Use the [policy content design](https://bitwisecook.github.io/bigip-control-rs/docs/design/policy-content.html)
to review ownership and execution boundaries for declared content.
