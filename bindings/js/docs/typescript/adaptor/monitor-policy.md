# MonitorPolicyFields

[TypeScript manual](../../../typescript.md#api-reference)
· [Binding protocol](../protocol.md#monitor_policy)
· [Type declaration](../../../protocol/index.mts)

`MonitorPolicyFields` is the wire form of a parsed monitor expression.
It describes the pool's rule for combining configured monitors. It
does not measure member health. For parsed object paths and a common
class API, use [MonitorPolicy](../../../../../typescript-api/classes/MonitorPolicy.html).

## Fields

| Mode | Additional fields | Meaning |
| --- | --- | --- |
| `inherit` | None | Use the applicable default policy. |
| `disabled` | None | The expression selects no monitors. |
| `all_of` | `monitors` | Every listed monitor must succeed. |
| `at_least` | `minimum`, `monitors` | At least the minimum number of listed monitors must succeed. |

<a id="monitor-policy-diagram"></a>

<!-- diagram: linked observation-flow -->

![A pool rule is configured evidence. Reading its monitor paths does not get health results.](../../../../../docs/guides/observation-flow.svg)

## Usage

Check `mode` before you use `minimum` or `monitors`. The wire
`monitor_policy` call runs synchronously. It only parses the expression.

<a id="narrow-the-monitor-policy"></a>

<!-- example-links: dynamic-wire-monitor-policy -->

```typescript
import { invoke } from "bigip-control/protocol";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
if (policy.mode === "at_least") {
  console.log(policy.minimum, policy.monitors.join(" "));
}
```

Save the snippet as `monitor-policy-fields.mts` and run
`node monitor-policy-fields.mts` after installing the Node.js binding.
Expect `1 /Common/tcp /Common/https`.

The [complete class example](../../../examples/adaptor/monitor_policy.mts)
parses the same expression and prints the path parts:

```sh
node bindings/js/examples/adaptor/monitor_policy.mts "min 1 of { /Common/tcp /Common/https }"
```

Expect `at_least 1` and the two monitors in the `Common` partition.

[Wire request and result](../../../../protocol/docs/monitor-policy.md)
· [Pool monitor policy](../../../typescript.md#read-a-pool-monitor-policy)
