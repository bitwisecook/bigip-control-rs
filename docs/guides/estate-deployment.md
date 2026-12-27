# Preview and rehearse an LTM and GTM deployment

[Estate orchestration](estate.md) · [API coverage](../../bindings/coverage.md)

The
[checkout manifest and fixture observations](../../fixtures/estate/checkout-rehearsal.json)
describe an LTM TCP monitor, pool and virtual server. They also describe a GTM
server virtual, an A pool and an A wide IP. The coordinator applies
dependencies before activation. It makes sure that the serving path operates
before it publishes the wide IP.

![DNS publication points clients to the east LTM listener and backend pool.](estate-topology.svg)

See the [checkout object map](../design/checkout-workload.md#object-mapping) and [deployment timeline](../design/checkout-workload.md#preview-and-prepare) for the corresponding LTM and DNS resources and their order.

## Give the planner evidence for each authority

Install the Python binding and start with the supplied fixture. Run the offline preview to see the dependencies. Add an SCF to exercise a [driver](../glossary.rst#term-Driver) read. Rehearse a publication refusal before using a connected transaction.

<a id="guide-estate-deployment-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![Manifest and inventory enter planning. Baseline evidence governs the preview. A separate checked execution uses the accepted plan.](plan-flow.svg)

[Estate definition](../design/estate-definition.md) · [Python rehearsal](../../bindings/python/docs/reference/estate/rehearse.md) · [Diagram source](plan-flow.dot)

<a id="guide-estate-deployment-flow-example"></a>

Run the Python fixture with the binding installed. The unknown pool observation blocks the preview. The fixture that refuses publication restores the pool to versioned absence.

```bash
python bindings/python/examples/estate/observed_object.py
```

## Preview with real observations

Bind each authority in the manifest to its own read driver.

| Driver | Source | Writer identity |
| --- | --- | --- |
| `rest` | HTTPS | REST gets the device identity when it connects and compares it with the writer in the manifest. Examples are `machineId:<id>` and `baseMac:<address>`. |
| `ssh` | tmsh over SSH | The writer is the host that you configure explicitly. |
| `archive` | SCF, UCS or QKView | An archive read has no live writer identity. |

Missing or incomplete observations block the affected steps and the steps that
depend on them. If a driver cannot connect, the preview blocks only the steps
that depend on its authority, and gives the error as a diagnostic.

No driver reports an owner or proves that an object does not exist. Thus an
object that differs, or that is not there, gives `blocked`. Only observations
that you supply, as in a rehearsal, can give `create` or `update`.

The preview compares endpoints as values. An endpoint without a folder is in the
partition of its object, and the order of pool members has no effect.

To read through tmsh, use the `ssh` driver, or set the `tmsh` option of the REST
connection. That option sends a typed `tmsh list` as a POST. The REST transport
rejects every other POST that a program sends.
[Driver coverage](../../bindings/coverage.md)

See the deployment examples in the
[language manuals](../../bindings/README.md).

## Rehearse apply and rollback

A rehearsal opens no management connections. It uses explicit fixture
observations as the initial state, and an in-memory checkpoint. Every binding
uses the same Rust virtual transaction. Use the fixture observations only for
rehearsal.

| Input | Effect |
| --- | --- |
| `reject` | Refuse the forward write for this object. If you set it to the wide IP, the rehearsal compensates the earlier LTM and GTM changes. |
| `fail_verification` | Fail the readback or the readiness verification for this object. |
| `rollback_after_apply` | After a successful apply, restore the initial state. |
| `block_drain` | Hold the simulated drain barrier after publication is restored. The result stays in `rollback` and lists the protected dependencies as pending. |

## Live apply

Live writes are disabled. A rehearsal runs the order of steps, verification,
rollback and drain barriers with isolated fixtures.
