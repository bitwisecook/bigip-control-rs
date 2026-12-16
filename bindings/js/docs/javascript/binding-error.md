# BindingError

[JavaScript manual](../../README.md#api-reference)

This class extends the standard JavaScript `Error`. If the library rejects an
operation, the call throws this type with the message and the
[protocol code](../../../protocol/docs/README.md#errors).

## constructor

`new BindingError(code, message)`

## code

Machine-readable rejection code.

```javascript
import { BindingError, invoke } from "./index.mjs";

try {
  invoke("monitor_policy", "min 2 of { /Common/tcp }");
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(error.code, error.message);
}
```
