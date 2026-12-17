# application.PlanApplication

[Go applications](index.md) · [Application plan protocol](../../../../protocol/docs/application-plan.md)

![Go plans the east canary before promotion at both sites.](../../../examples/canary.svg)

```go
func PlanApplication(ctx context.Context, client bigip.Client, release Release) (ApplicationPlan, error)
```

The ingress map of the [Release](release.md) must refer to objects in the
topology. The plan contains the names of the revisions and the stages in order.
Each stage has the traffic allocations before and after it, and its estate
steps.

<!-- example: source bindings/go/examples/estate/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate/estate release ../../../fixtures/estate/checkout-two-site-release.json)
```
