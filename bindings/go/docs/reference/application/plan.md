# Client.PlanApplication

[Go applications](index.md) · [Application plan protocol](../../../../protocol/docs/application-plan.md)

![Go plans the east canary before promotion at both sites.](../../../examples/canary.svg)

```go
func (client Client) PlanApplication(ctx context.Context, release Release) (ApplicationPlan, error)
```

Pass a [Release](release.md) whose ingress maps refer to the topology.
The plan contains the revision names and ordered stages, including
before/after allocations and estate steps.

<!-- example: source bindings/go/examples/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate release ../../../fixtures/estate/checkout-two-site-release.json)
```
