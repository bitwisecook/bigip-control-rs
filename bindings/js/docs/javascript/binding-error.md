# BindingError

[JavaScript manual](../../README.md#api-reference)

This class extends the standard JavaScript `Error`. If the library rejects an
operation, the call throws this type with the message and the
[protocol code](../../../protocol/docs/README.md#errors).

## constructor

`new BindingError(code, message, detail = null, { cause, record })`

## Properties

- `code`: the namespaced code of the taxonomy, such as `bigip.read.failed`.
- `record`: the whole error as the library gave it, or null. It has the class, the
  delivery and the retry advice.
- `detail`: the fields of an error on a declared application, or null.
- `cause`: the error of your exchange, if it failed during the operation.

```javascript
import { BindingError, invoke } from "./index.mjs";

try {
  invoke("monitor_policy", "min 2 of { /Common/tcp }");
} catch (error) {
  if (!(error instanceof BindingError)) throw error;
  console.error(error.code, error.message);
}
```
