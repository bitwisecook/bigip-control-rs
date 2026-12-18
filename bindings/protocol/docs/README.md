# Offline protocol version 1

[Manual index](../../README.md)

Send one JSON object in UTF-8 with `version`, `operation` and `input`. The
dispatcher rejects a request that has other fields at the top level. A request
can be 16 MiB or smaller, with its envelope.

- [Monitor policy](monitor-policy.md)
- [Estate preview](estate-preview.md)
- [Application plan](application-plan.md)
- [Profile replay](profile-replay.md)
- [Profile disassembly](profile-disassemble.md)
- [Rule timing](profile-timing.md)
- [Connection table](connection-sample.md)
- [Declared application](declared.md)
- [Secrets of a plan](secrets.md)
- [tmsh](tmsh.md)
- [Errors](#errors)

## Response

The response is `{"version":1,"catalogue":"…","result":…}` or
`{"version":1,"catalogue":"…","error":{"code":"…","message":"…"}}`. The
`catalogue` field is the digest of the catalogue that the library was built with, as `sha256:` and hex, the same form as the digest of a view.
A process on the other side of the protocol compares it with its own digest, so
two builds with different kinds or fields do not mix silently. Rust, Python, C, C++, Tcl, Java
and Wasm return this envelope in the form that their manual describes. Go, Ruby,
JavaScript and TypeScript return only the result. In those languages, a rejected
operation is an error.

### Errors

The `error` of a response is the record of the error, as errors.md
["Across the bridge"](../../../docs/design/errors.md#across-the-bridge) shows:
`code` and `class` of the taxonomy, `retry`, `delivery`, `retryable`,
`operation`, `target`, `device`, `source`, `native`, `attempts` and `cause`.
A binding makes its native error from this record.

`legacy_code` is the code of this protocol in the table below. It goes in the
next minor version. Use `code` and `class`.

| Legacy code | Code of the taxonomy | Meaning |
| --- | --- | --- |
| `invalid_request` | `bigip.protocol.invalid-request` | The request is malformed, or the input of the operation is not valid. |
| `unsupported_version` | `bigip.protocol.version` | The protocol version is an integer other than 1. |
| `unknown_operation` | `bigip.protocol.operation` | This version does not have the operation. |
| `request_too_large` | `bigip.protocol.too-large` | The request is larger than 16 MiB. |
| `driver_error` | `bigip.read.failed`, with the class of the cause | The connection or the read failed. |
| `denied` | `bigip.protocol.denied` | The role of the account does not permit the request. |
| `unauthenticated` | `bigip.protocol.unauthenticated` | The password of the account has expired. |
| `wrong_device` | `bigip.device.identity-changed` | The identity of the appliance changed during the read. |
| `edit_refused` | `bigip.edit.refused` | A draft refused a change. |
| `deployment_blocked` | `bigip.deploy.blocked` | A check refused the deployment. The message gives each reason. |

The host binding reports the errors of its own process. Examples are a bridge that
does not start, a cancelled request, a transport error and output that it cannot
decode.

The [estate deployment guide](../../../docs/guides/estate-deployment.md) describes
`managed_observe`, `estate_preview_drivers` and `estate_rehearse`.
`estate_rehearse` operates on all hosts. The other two connect to a device, so
they operate only on a native host. They cannot write to the device.
The [coverage page](../../coverage.md#native-binding-entry-points) lists all the
operations, with the function that each binding has for them.
