# Node.js JavaScript binding

[API and driver coverage](../rendered/coverage.md)

Use Node.js 18 or later with `bigip-control-bridge` on PATH. Import `index.mjs`.
For TypeScript, see the [TypeScript guide](typescript.md).

```js
import { invoke } from "./index.mjs";

const policy = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }");
console.log(policy.mode, policy.minimum);
```

Pass `{ executable, timeout }` to select a binary or set the process timeout in
milliseconds. An operation failure throws `BindingError` with its protocol
code. Process and JSON failures throw ordinary JavaScript errors.

See the [operations](../README.md#requests-and-responses) and
[Wasm guide](../wasm/README.md) for browsers.

## API reference

- [invoke](../rendered/javascript/invoke.md)
- [BindingError](../rendered/javascript/binding-error.md)
- [Operations and error codes](../rendered/protocol/README.md)
