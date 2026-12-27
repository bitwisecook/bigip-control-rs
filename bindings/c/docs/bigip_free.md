# Release a C protocol reply

<a id="bigip_free"></a>

Pass a reply owned by [`bigip_invoke()`](bigip_invoke.md) to
`bigip_free()` after the last read. A `NULL` pointer is safe.
Borrowed strings from a native view have the lifetime of that
[view](read-a-snapshot.md#read-a-listener-and-its-pool).

[Native function](../../../c-family-api/bigip_8h.html#acb4fee9d744d39e4cd8e897262eef09d) ·
[Protocol reply](../../protocol/docs/README.md#response)

## Release the owned buffer

<a id="release-owned-bridge-reply"></a>

```c
bigip_free(response);
response = NULL;
```

Use the [complete C example](index.md#run-one-bridge-request) to see where
the buffer is allocated, read and released.
