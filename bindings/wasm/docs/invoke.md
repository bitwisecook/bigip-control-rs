# invoke

[WebAssembly manual](../README.md)
· [Binding protocol](../../protocol/docs/README.md)
· [Browser helper initialisation](../../../wasm-api/functions/useModule.html)

`invoke(request: string): string` runs one versioned protocol request in
the Wasm instance. Initialise the module asynchronously before the first
call. After initialisation, `invoke` is synchronous and uses the data in
the request. It makes no BIG-IP connection.

<a id="wasm-protocol-layers"></a>

<!-- diagram: linked dynamic-browser-wire-protocol-flow -->

![A versioned request enters the Wasm protocol function. The caller reads the returned JSON envelope.](../../diagrams/wire-protocol-flow.svg)

## Interpret the envelope

Read `result` for success and `error` for a protocol refusal. Preserve
the returned `error.code` and its diagnostic. An error that prevents the
module from encoding a response is a JavaScript exception. Treat that
exception separately from a returned refusal. The typed browser helpers
convert protocol refusals to [BigipError](../../../wasm-api/classes/BigipError.html).

## Parse and reject monitor expressions

Save this program as a browser module in a bundler project with
`bigip-control-wasm` installed. Open the page and inspect its console.

<a id="read-a-wasm-protocol-envelope"></a>

<!-- example-links: dynamic-browser-protocol-invoke -->

```javascript
import init, { invoke } from "bigip-control-wasm";

await init();
// Each call has a version, an operation and an input, as JSON.
function request(input) {
  return JSON.parse(invoke(JSON.stringify({ version: 1, operation: "monitor_policy", input })));
}

// The first monitor rule is good. The second one needs two monitors, and has only one.
const accepted = request("/Common/tcp");
const refused = request("min 2 of { /Common/tcp }");

if (accepted.error) throw new Error(accepted.error.code);
if (!refused.error) throw new Error("expected a refusal");

console.log(accepted.result.monitors[0]);
console.log(refused.error.code);
```

Expect `/Common/tcp` and `bigip.protocol.invalid-request`.
For a complete browser example that uses the higher-level class, run the
[endpoint and monitor module](../examples/model/endpoint.mjs).

[Monitor operation](../../protocol/docs/monitor-policy.md)
· [Browser fixture errors](checked-execution.md)
