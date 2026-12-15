# Offline protocol version 1

[Manual index](../../README.md)

Send one UTF-8 JSON object with `version`, `operation`, and `input`.
Requests with extra top-level fields are rejected. The wire dispatcher limits
requests to 16 MiB, including the envelope.

- [Monitor policy](monitor-policy.md)
- [Estate preview](estate-preview.md)
- [Application plan](application-plan.md)
- [Profile replay](profile-replay.md)
- [Profile disassembly](profile-disassemble.md)
- [Rule timing](profile-timing.md)
- [Connection table](connection-sample.md)
- [Errors](#errors)

## Response

The wire response is `{"version":1,"result":…}` or
`{"version":1,"error":{"code":"…","message":"…"}}`. Rust, Python, C, C++,
Tcl, Java and Wasm return this envelope in their language's documented form.
Go, Ruby, JavaScript and TypeScript return the result and expose a rejected
operation as an error.

### Errors

| Code | Meaning |
| --- | --- |
| `invalid_request` | Malformed request, invalid operation input or failed validation. |
| `unsupported_version` | An integer protocol version other than 1. |
| `unknown_operation` | The operation is absent from this version. |
| `request_too_large` | Input exceeds 16 MiB when passed to the wire dispatcher. |
| `wrong_device` | The appliance identity changed during a statistics read. |

Subprocess launch, cancellation, output decoding and transport errors belong
to the host binding. The command-line entry point may reject an oversized
request before the dispatcher and exit with a failure status.

The [estate deployment guide](../../../docs/guides/estate-deployment.md) describes
`managed_observe`, `estate_preview_drivers`, and `estate_rehearse`.
The rehearsal operation is portable. The connected operations require a
native host and cannot submit mutations.
