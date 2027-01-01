# Traffic allocation and application releases

[Stack manual](README.md) · [Application API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/index.html) · [Python examples](../../bindings/python/docs/stack-examples.md#traffic-allocation-and-application-releases)

Application rollout selects the serving revision that receives traffic, and
when to go to the next stage. Estate makes the changes for one stage and makes
sure that they are correct.

To define a new application, use the [checkout input and placement walkthrough](../design/checkout-workload.md#application-input). It follows the input to [objects and devices](../design/checkout-workload.md#object-mapping) and compares [native, iApps, iApps LX, Declarative API and AS3 workloads](../design/checkout-workload.md#choose-a-workload-form). Use the
[workload timeline](../design/diagrams/workload-timeline.html#define) to follow
each form from definition to recovery.

Make the allocation decision at an existing client-facing listener. Put blue
and green behind that listener, with different downstream targets.

You can use the same method for a planned rename or migration:

1. Build a peer serving path.
2. Move the traffic to the new path and make sure that it operates correctly.
3. Drain the old path.
4. Retire the old path.

![All-blue advances to an east 5% canary. Promotion either moves both sites to green or restores the previous allocation.](blue-green.svg)

## Choose a stage before you change traffic

Supply the current and desired revisions, ingress and strategy. Inspect the [allocations](../glossary.rst#term-Release) in the resulting plan. Use an estate transaction to execute one accepted stage. Check its result before promoting the next stage.

<a id="guide-application-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![A release and its inventory go to the estate planner. Qualify the plan towards execution.](plan-flow.svg)

[Application schema](../design/application-schema.md) · [Python planning reference](../../bindings/python/docs/reference/application/plan.md) · [Diagram source](plan-flow.dot)

<a id="guide-application-flow-example"></a>

Run the Python example with the binding installed. Inspect the east canary allocation and the subsequent promotion allocations.

```bash
python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

## Allocation

`Plan::allocate` takes an ingress and the `before` and `after` target weights
in basis points. Each allocation has a total of 10,000, where 500 equals 5
percent. The plan makes sure that the targets belong to the serving graph, and
it keeps the necessary dependencies. It compares canonical typed endpoint and
object values.

The plan models allocation at LTM listeners only. Policy, persistent sessions,
DNS caches and the properties of requests change the traffic that each target
gets. Thus the intended weights and the measured distribution are different
inputs.
[Traffic allocation reference](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/struct.Allocation.html)

## Release strategies and gates

| Strategy or decision | Result |
| --- | --- |
| Blue/green | One promotion from all-blue to all-green across the selected sites. |
| Canary | A sequence of green weights for the selected sites, then full promotion. Other sites keep their previous allocation. |
| Hold | The Rust rollout stays at the stage while the caller waits for readiness or observations. |
| Approve | Applies or reconciles the current stage. If the stage is verified and there is another stage, the release goes to that stage. |
| Reject | Compensates the current stage to its earlier verified allocation and reports the pending objects. |

Supply telemetry and approvals at the application boundary. Clients can supply
these policy inputs: sample windows, readiness, error rate, latency, realised
weights and approval. Rust has explicit gate decisions.

The library does not change live traffic, and it does not promote a release
automatically from telemetry. It does not supply a durable service for a full
release. The Python fixture uses the same checked branches with in-memory
observations.

## DNS that the release must not move

Your program decides which DNS records and scopes a release must not move. The
SDK cannot know each client or record that uses an address: a record can be in
another DNS service, and a client can keep an old answer. Thus the SDK does not
derive an exclusion from the addresses, and it gives no warning if one is
missing.

Before you make the stages, find each DNS name that gives an address of the
release. If a name gives one address for blue and for green, a change of its
answer cannot move traffic between them. Set the reason in `excluded` for that
scope, and move the traffic at the listener.

```python
from bigip_control import release

# Name the two versions. Give a reason for each scope that the release does not change.
view: release.ReleaseView = {
    "application": "checkout",
    "blue_revision": "1",
    "green_revision": "2",
    "scopes": {
        "dns": {"excluded": "the two revisions have one address"},
        "edge": {},
    },
}
```

A stage that moves an excluded scope is refused before a device changes, and
the error gives your reason. In Rust, the field is `Scope::excluded`.

## Rehearse a canary

Preview the two-site fixture from the repository root.

```sh
f5-query application-plan fixtures/estate/checkout-two-site-release.json
```

Apply the east canary, and rehearse a west refusal during promotion.

[Python example](../../bindings/python/docs/stack-examples.md#traffic-allocation-and-application-releases)

The failed promotion restores the canary allocation that came before it. A
policy that returns the full application to blue must also reverse that
canary, as a separate checked transition. Keep blue until the traffic is
drained and the rollback window lets you retire it.
[Gate and recovery design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-application-rollouts.md#gate-and-recovery-policy)
