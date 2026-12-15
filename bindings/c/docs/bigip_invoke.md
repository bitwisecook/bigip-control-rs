# bigip_invoke

[C manual](index.md#api-reference)

```c
bigip_status bigip_invoke(const char *executable, const char *request, char **response);
```

| Parameter | Meaning |
| --- | --- |
| `executable` | Path or name of `bigip-control-bridge`. Use `NULL` to search `PATH`. |
| `request` | NUL-terminated UTF-8 version 1 request. |
| `response` | Receives the NUL-terminated JSON envelope on success. Set to `NULL` on failure. |

The return value reports transport status. Operation errors are carried in the JSON envelope.


See the [complete example](index.md).
