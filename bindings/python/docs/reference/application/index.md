# Python applications and traffic rollouts

[Python manual](../../index.md) · [Application layer](../../../../../docs/guides/application.md)
[`TrafficStage`](../../../../../python-api/api/bigip_control.release.TrafficStage.html#bigip_control.release.TrafficStage) · [Application design](../../../../../docs/design/application-schema.md)

## Choose a release workflow

The application layer turns a desired release into staged [estate](../../../../../docs/glossary.rst#term-Estate) changes. Plan the traffic allocations first, then execute each accepted stage through a checked transaction.

<a id="application-diagram"></a>

![Green traffic goes from zero to an east canary to promotion at both sites. On refusal the previous canary allocation is restored.](../../../../../docs/guides/blue-green.svg)

- [Plan an application release](plan.md)
- [Release and stage schema](release.md)
- [Move traffic with your own strategy](traffic.md)
- [Commit and revert a stage](../../stack-examples.md#commit-and-revert-a-canary-on-simulated-devices)
