# Client.PlanApplication

[Go applications](index.md) · [Application plan protocol](../../../protocol/application-plan.md)

![Go plans the east canary before promotion at both sites.](../../../../examples/go-canary.svg)

```go
func (client Client) PlanApplication(ctx context.Context, release Release) (ApplicationPlan, error)
```

Pass a [Release](release.md) whose ingress maps refer to the topology.
The plan contains the revision names and ordered stages, including
before/after allocations and estate steps.

<!-- example: source wrapper/examples/go/estate/main.go -->

```sh
(cd wrapper/examples/go && go run ./estate release ../../../docs/design/f5/examples/checkout-two-site-release.json)
```
