# bigip-control/protocol

[JavaScript manual](../../README.md#api-reference)
· [TypeScript signatures](../typescript/protocol.md)
· [Binding protocol](../../../protocol/docs/README.md)

Use this subpath to send an offline request from a bridge or
custom integration. Both functions are synchronous and run in the
Node.js process. Use the higher-level [adaptor](../../README.md#open-an-adaptor)
for device connections and checked changes.

<a id="javascript-wire-protocol-flow"></a>

<!-- diagram: linked dynamic-node-wire-protocol-flow -->

![An offline call sends one request to the binding and reads its result or refusal.](../../../diagrams/wire-protocol-flow.svg)

## invoke(operation, input)

Returns the result of the operation. The input must be serialisable
as JSON. A protocol refusal throws a [BigipError](../../../../typescript-api/classes/BigipError.html).
Check its `code` before using the message for diagnosis.

<a id="parse-a-monitor-expression"></a>

<!-- example-links: dynamic-javascript-protocol-invoke -->

```javascript
import { invoke } from "bigip-control/protocol";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
console.log(policy.mode, policy.minimum, policy.monitors.join(" "));
```

Save the snippet as `monitor-result.mjs` and run `node monitor-result.mjs`
with the Node.js binding installed. Expect
`at_least 1 /Common/tcp /Common/https`.

## respond(request)

Takes JSON text for a versioned request and returns JSON text for an
envelope. A protocol refusal appears in `error` in the envelope. A
non-string argument or failure to run the module can throw an exception.

<a id="read-a-protocol-refusal"></a>

<!-- example-links: dynamic-javascript-protocol-respond -->

```javascript
import { respond } from "bigip-control/protocol";

const request = { version: 1, operation: "monitor_policy", input: "min 2 of { /Common/tcp }" };
const reply = JSON.parse(respond(JSON.stringify(request)));
if (!reply.error) throw new Error("expected a refusal");
console.log(reply.error.code);
```

Save the snippet as `monitor-refusal.mjs` and run `node monitor-refusal.mjs`.
Expect `bigip.protocol.invalid-request`. The two expressions use the
same [monitor operation](../../../protocol/docs/monitor-policy.md).

[Versioned response fields](../../../protocol/docs/README.md#response)
· [Protocol refusals](../../../protocol/docs/README.md#errors)
