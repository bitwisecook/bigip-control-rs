# bigip_invoke

[C manual](index.md#api-reference)

```c
bigip_status bigip_invoke(const char *executable, const char *request, char **response);
```

| Parameter | Meaning |
| --- | --- |
| `executable` | Path or name of `bigip-control-bridge`. Use `NULL` to search `PATH`. |
| `request` | UTF-8 JSON request for protocol version 1, with a NUL at the end. The limit is 16 MiB. |
| `response` | Output for the JSON reply, with a NUL at the end. If the function fails, it is `NULL`. |

The return value shows only if the bridge replied. If the bridge rejected the
operation, the value is `BIGIP_OK` and the reply contains the error. Free the
reply with [`bigip_free`](bigip_free.md).

See the [complete example](index.md).
