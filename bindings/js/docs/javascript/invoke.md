# invoke

[JavaScript manual](../../README.md#api-reference)

```javascript
invoke(operation, input, { executable = "bigip-control-bridge", timeout } = {})
```

This synchronous function returns the parsed `result`. The input must be
serialisable as JSON. `executable` is a program on PATH or a path that you
supply. `timeout` is the limit of the process in milliseconds. By default there
is no limit, because each driver has its own.

If the library rejects the operation, the function throws a
[BindingError](binding-error.md). If the process fails, or if the response is
not a valid JSON envelope, it throws an ordinary `Error`.

```javascript
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "/Common/tcp", { timeout: 5000 });
console.log(policy.monitors);
```

[Operation inputs and examples](../../../protocol/docs/README.md)
