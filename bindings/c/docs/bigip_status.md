# Check the bridge transport result in C

<a id="bigip_status"></a>

`bigip_status` tells whether the local bridge request returned a reply.
An operation can fail inside a reply that has status `BIGIP_OK`.
Read the [protocol error](../../protocol/docs/README.md#errors) before
treating the operation as successful.

[Native enum](../../../c-family-api/bigip_8h.html#ab4d1c66eeeb31fc09a72956e9fb5b874) ·
[Invoke the bridge](bigip_invoke.md) ·
[Native transaction errors](errors-and-recovery.md)

## Read the status

| Status | Meaning |
| --- | --- |
| `BIGIP_OK` | The bridge sent a reply. Inspect its result or error. |
| `BIGIP_INVALID_ARGUMENT` | A necessary argument is `NULL`. |
| `BIGIP_PROCESS_ERROR` | The request could not run, or the bridge stopped with an error. |
| `BIGIP_OUTPUT_ERROR` | The reply is empty, cannot be read, or exceeds 64 MiB. |

## Check before decoding

<a id="check-transport-status"></a>

```c
char *response = NULL;
bigip_status status = bigip_invoke(NULL, request, &response);
if (status != BIGIP_OK) {
    fprintf(stderr, "bridge transport status %d\n", status);
    return EXIT_FAILURE;
}
```

The [complete C example](index.md#run-one-bridge-request) contains a valid
monitor request, prints the reply and releases its buffer.
