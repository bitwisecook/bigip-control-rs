# invoke

[JavaScript manual](../../README.md#api-reference)

```javascript
invoke(operation, input)
```

This synchronous function runs an operation that needs no device, in the process of your
program. It returns the parsed `result`. The input must be serialisable as JSON.

If the library rejects the operation, the function throws a
[BindingError](binding-error.md).

```javascript
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "/Common/tcp");
console.log(policy.monitors);
```

[Operation inputs and examples](../../../protocol/docs/README.md)
