# invoke

[WebAssembly manual](../README.md)

```typescript
invoke(request: string): string;
```

First call the default asynchronous initialiser of the generated module.
Then `invoke` dispatches one request in memory and returns the JSON response
envelope. If the library rejects the operation, the envelope has an `error`
member. If the module cannot encode the response, the call throws a JavaScript
error.

```javascript
import init, { invoke } from "./dist/bigip_control_wasm.js";

await init();
const reply = JSON.parse(invoke(JSON.stringify({
  version: 1,
  operation: "monitor_policy",
  input: "/Common/tcp",
})));
if (reply.error) throw new Error(reply.error.message);
console.log(reply.result.monitors);
```

[Operation inputs and examples](../../protocol/docs/README.md)
