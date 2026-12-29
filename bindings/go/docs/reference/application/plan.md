# application.PlanApplication

[Go applications](index.md) · [Application plan protocol](../../../../protocol/docs/application-plan.md) ·
[Go API](../../../../../go-api/application/ApplicationPlan.html#PlanApplication)

```go
func PlanApplication(ctx context.Context, client bigip.Client, release Release) (ApplicationPlan, error)
```

The [Release](release.md) supplies a topology and matches each ingress to
its listener and blue and green targets. `PlanApplication` uses the local
linked native library. It returns planned stages and their traffic allocations and
ordered estate steps. It makes no device request.

<a id="go-application-placement-flow"></a>

<!-- diagram: linked plan-flow -->

![The release topology supplies the authorities and object dependencies used to plan a stage.](../../../../../docs/guides/plan-flow.svg)

## Read the checkout placement

The [two-site checkout fixture](../../../../../fixtures/estate/checkout-two-site-release.json)
uses `/Common/checkout` on both `east` and `west`. In Go, a
[`model.ObjectID`](../../../../../go-api/model/ObjectID.html) identifies the
listener by authority, kind and full path. The path alone would match both
listeners. Look up the writer in the topology's
[`Authorities`](../../../../../go-api/estate/Manifest.html#Authorities) map.
This fixture assigns `east-a` to `east` and `west-a` to `west`.

For the fixture, stage 1 plans 500 basis points of green traffic on `east`.
West stays on its existing blue allocation. Stage 2 plans all green on both
authorities. The `After` weights describe the planned allocation at each
listener. This is placement and traffic intent. Live readiness, measured
traffic and DNS publication need separate evidence.

<a id="resolve-go-stage-writers"></a>

After `PlanApplication` returns `plan`, use the same `release` to resolve
the first stage's [steps](../../../../../go-api/application/Stage.html#Steps):

```go
for _, step := range plan.Stages[0].Steps {
    object := step.ID
    writer := release.Topology.Authorities[object.Authority].Writer
    fmt.Printf("%s %s %s\n", writer, object.Kind, object.Name)
}
```

The east pools precede the east listener in dependency order.

```text
east-a ltm/pool /Common/checkout-backend
east-a ltm/pool /Common/checkout-green
east-a ltm/virtual /Common/checkout
```

[Checkout estate placement](../../../../../docs/design/checkout-workload.md#estate-placement) ·
[How stages allocate traffic](../../../../../docs/guides/application.md#allocation) ·
[Placement](../../../../../docs/glossary.rst#term-Placement)

## Run the full release fixture

Use the [Go example setup](../../getting-started.md) and put the matching
the native Go SDK installed. The [existing estate example](../../../examples/estate/estate/main.go)
loads the release and prints the full plan as JSON. Compare `allocations`
and `steps` in the output with the placement above.

```sh
(cd bindings/go/examples && go run ./estate/estate release ../../../fixtures/estate/checkout-two-site-release.json)
```

<!-- example: source bindings/go/examples/estate/estate/main.go -->
