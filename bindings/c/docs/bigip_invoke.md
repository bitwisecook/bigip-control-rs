# Invoke one bridge operation in C

<a id="bigip_invoke"></a>

Use `bigip_invoke()` for a JSON binding protocol request. It starts one
local bridge process and waits for its reply. For a typed adaptor
transaction, use the [native C API](check-a-change.md).

[Native function](../../../c-family-api/bigip_8h.html#afaeecb9b232846e82912ee6e02336253) ·
[Protocol request and response](../../protocol/docs/README.md) ·
[Transport status](bigip_status.md)

## Pass the request and receive the reply

<a id="c-bridge-signature"></a>

```c
bigip_status bigip_invoke(const char *executable, const char *request, char **response);
```

| Parameter | Meaning |
| --- | --- |
| `executable` | Path or name of `bigip-control-bridge`. Use `NULL` to search PATH. |
| `request` | NUL-terminated UTF-8 JSON request for protocol version 1. The bridge limit is 16 MiB. |
| `response` | Address of the output pointer. On success it holds an owned NUL-terminated JSON reply. On failure it is set to `NULL`. |

On `BIGIP_OK`, decode the envelope and inspect its `result` or `error`.
Release the reply with [`bigip_free()`](bigip_free.md).

## Run a monitor request

The [complete C example](index.md#run-one-bridge-request) runs an offline
monitor request and prints an envelope with a `result` field. Build it
against the POSIX bridge source, then put the bridge executable on PATH.
