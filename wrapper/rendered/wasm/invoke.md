# invoke

[WebAssembly manual](../../wasm/README.md)

```typescript
invoke(request: string): string;
```

Call the generated module's default asynchronous initialiser first.
`invoke` then dispatches one request in memory and returns the JSON response
envelope. An operation rejection appears in the returned `error` member.
A failure to encode the response raises a JavaScript error.

```javascript
import init, { invoke } from "./dist/tcl_bigip_bindings_wasm.js";

await init();
const reply = JSON.parse(invoke(JSON.stringify({
  version: 1,
  operation: "monitor_policy",
  input: "/Common/tcp",
})));
if (reply.error) throw new Error(reply.error.message);
console.log(reply.result.monitors);
```

[Operation inputs and examples](../protocol/README.md)
