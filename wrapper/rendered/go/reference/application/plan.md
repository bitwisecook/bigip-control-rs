# Client.PlanApplication

[Go applications](index.md) · [Application plan protocol](../../../protocol/application-plan.md)

```go
func (client Client) PlanApplication(ctx context.Context, release Release) (ApplicationPlan, error)
```

Pass a [Release](release.md) whose ingress maps refer to the topology.
The plan contains the revision names and ordered stages, including
before/after allocations and estate steps.

```go
plan, err := client.PlanApplication(ctx, release)
```
