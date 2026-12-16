# bigip_status

[C manual](index.md#api-reference)

| Status | Meaning |
| --- | --- |
| `BIGIP_OK` | The bridge sent a reply. The reply can contain an error. |
| `BIGIP_INVALID_ARGUMENT` | A necessary argument is `NULL`. |
| `BIGIP_PROCESS_ERROR` | The bridge did not start, or it stopped with an error. |
| `BIGIP_OUTPUT_ERROR` | The reply is empty, not readable or larger than 64 MiB. |

See the [complete example](index.md).
