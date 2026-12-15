# Traffic allocation and application releases

[Stack manual](README.md) · [Application API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/application/index.html) · [Python fixture API](../../bindings/python/docs/fixture-rollout.md)

Application rollout selects which serving revision should receive traffic
and when to advance. Estate executes and verifies the changes that realise
one stage. Take the allocation decision at an existing client-facing
listener, with blue and green behind it through distinct downstream
targets. A planned rename or migration can use the same approach by
building a peer serving path first, shifting and verifying traffic, then
draining the former path before retirement.

![All-blue advances to an east 5% canary. Promotion either moves both sites to green or restores the previous allocation.](blue-green.svg)

## Allocation

`Plan::allocate` takes an ingress and `before` and `after` target weights
in basis points. Each allocation totals 10,000, where 500 equals 5 percent.
The plan checks that targets belong to the serving graph, retains needed
dependencies, and compares canonical typed endpoint and object values.
The first implementation models allocation at LTM listeners. Policy,
persistent sessions, DNS caches and request characteristics affect realised
traffic, so intended weights and measured distribution are different inputs.
[Traffic allocation reference](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/struct.Allocation.html)

## Release strategies and gates

| Strategy or decision | Result |
| --- | --- |
| Blue/green | One promotion from all-blue to all-green across the selected sites. |
| Canary | A sequence of scoped green weights, then full promotion. Omitted sites retain their previous allocation. |
| Hold | The Rust rollout leaves the stage in place while the caller waits for readiness or observations. |
| Approve | Apply or reconcile the current stage. Approving a verified stage advances the release when there is another stage. |
| Reject | Compensate the current stage to its prior verified allocation and report any pending objects. |

Provide telemetry and approvals at the application boundary. Clients can
supply sample windows, readiness, error rate, latency, realised weights and
approval as policy inputs. Rust exposes explicit gate decisions. Live traffic
mutation, automatic telemetry-driven promotion, and a supplied durable
whole-release service require further work. The Python fixture drives the
same checked branches with in-memory observations.

## Rehearse a canary

Preview the two-site fixture from the repository root.

```sh
f5-query application-plan fixtures/estate/checkout-two-site-release.json
```

Apply the east canary and rehearse a west refusal during promotion.

[Python example](../../bindings/python/docs/stack-examples.md#traffic-allocation-and-application-releases)

The failed promotion restores the preceding canary allocation. A policy
that returns the entire application to blue must also reverse that canary
as a separate checked transition. Keep blue until traffic drain and the
rollback window permit retirement.
[Gate and recovery design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-application-rollouts.md#gate-and-recovery-policy)
