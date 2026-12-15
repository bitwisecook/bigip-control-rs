# Preview and rehearse an LTM and GTM deployment

[Estate orchestration](estate.md) · [API coverage](../../bindings/coverage.md)

The [checkout manifest and fixture baselines](../../fixtures/estate/checkout-rehearsal.json)
describe an LTM TCP monitor, pool and virtual, then a GTM server virtual,
A pool and A Wide IP. The coordinator applies dependencies before activation
and verifies the serving path before publishing the Wide IP.

![DNS publication points clients to the east LTM listener and backend pool.](estate-topology.svg)

## Preview with real observations

Bind each authority in the manifest to its own read driver. REST uses the
appliance identity established at connection time and checks it against the
manifest writer, for example `machineId:<id>` or `baseMac:<address>`. SSH uses
the explicitly configured host as the writer. Archive reads
carry no live writer identity. Missing or incomplete observations block the
affected steps and their dependants.

The drivers accept `rest` (HTTPS), `ssh` (tmsh via SSH), and `archive` (SCF,
UCS or QKView). Read commands on the live REST utility carrier remain gated
by the transport's POST protection. Use SSH when tmsh is needed.
[Driver coverage](../../bindings/coverage.md)

See the deployment examples in the [language manuals](../../bindings/README.md).

## Rehearse apply and rollback

Rehearsal opens no management connections. It uses explicit fixture baselines,
the same Rust virtual transaction in every binding, and an in-memory
checkpoint. Use the fixture observations only for rehearsal.

| Input | Effect |
| --- | --- |
| `reject` | Refuse the forward write for this object. Setting it to the Wide IP exercises compensation of the earlier LTM and GTM changes. |
| `fail_verification` | Fail readback or readiness verification for this object. |
| `rollback_after_apply` | After a successful apply, restore the baseline. |
| `block_drain` | Hold the simulated drain barrier after publication is restored. The result remains in `rollback` and lists protected dependencies as pending. |

## Live apply

Live writes are disabled. Rehearsal exercises ordering, verification,
rollback and drain barriers with isolated fixtures.
