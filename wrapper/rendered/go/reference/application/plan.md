# Client.PlanApplication

[Go applications](index.md) · [Application plan protocol](../../../protocol/application-plan.md)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../layers/blue-green.svg)

```go
func (client Client) PlanApplication(ctx context.Context, release Release) (ApplicationPlan, error)
```

Pass a [Release](release.md) whose ingress maps refer to the topology.
The plan contains the revision names and ordered stages, including
before/after allocations and estate steps.

[Complete script and inputs](../../estate-deployment.md)
