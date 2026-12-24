# bigip-control/protocol

[JavaScript manual](../../README.md#api-reference)

This subpath is for a tool that speaks the [binding protocol](../../../protocol/docs/README.md),
such as a bridge to another language. A program uses the classes of `bigip-control`. Both
functions are synchronous, need no device, and run in the process of your program.

## invoke(operation, input)

Returns the `result` of an operation. The input must be serialisable as JSON. If the library
refuses the operation, the function throws a `BigipError`.

```javascript
import { invoke } from "bigip-control/protocol";

// Ask the library to read a tmsh monitor expression. The result has the names of the protocol.
const policy = invoke("monitor_policy", "/Common/tcp");
console.log(policy.monitors);
```

## respond(request)

Takes the JSON text of a request, and returns the JSON text of the reply. A refusal is a part
of the reply, so the function does not throw it.

```javascript
import { respond } from "bigip-control/protocol";

// This expression is not correct, so the reply has an `error` and no `result`.
const request = { version: 1, operation: "monitor_policy", input: "min 2 of { /Common/tcp }" };
console.log(JSON.parse(respond(JSON.stringify(request))).error.code);
```
