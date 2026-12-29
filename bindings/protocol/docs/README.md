# Offline protocol version 1

[Manual index](../../README.md)

Send one JSON object in UTF-8 with `version`, `operation` and `input`. The
dispatcher rejects a request that has other fields at the top level. A request
can be 16 MiB or smaller, with its envelope.

Run the command-line examples from the source checkout. They use the
[Rust protocol example](../examples/requests.rs) to dispatch the request locally.

- [Monitor policy](monitor-policy.md)
- [Estate preview](estate-preview.md)
- [Application plan](application-plan.md)
- [AS3, FAST or DO document](document-read.md)
- [Profile replay](profile-replay.md)
- [Profile disassembly](profile-disassemble.md)
- [Rule timing](profile-timing.md)
- [Connection table](connection-sample.md)
- [RRD history](#rrd-history)
- [Declared application](declared.md)
- [Secrets of a plan](secrets.md)
- [tmsh](tmsh.md)
- [Errors](#errors)

## Response

The response is `{"version":1,"catalogue":"…","result":…}` or
`{"version":1,"catalogue":"…","error":{"code":"…","message":"…"}}`. The
`catalogue` field is the digest of the catalogue that the library was built with, as `sha256:` and hex, the same form as the digest of a view.
Compare digests when you exchange results between builds with different kinds or fields. Rust, Python, C, C++, Tcl, Java
and Wasm return this envelope in the form that their manual describes. Go, Ruby,
JavaScript and TypeScript return only the result. In those languages, a rejected
operation is an error.

### Errors

The `error` of a response is the record of the error, as errors.md
["Across the bridge"](../../../docs/design/errors.md#across-the-bridge) shows:
`code` and `class` of the taxonomy, `retry`, `delivery`, `retryable`,
`operation`, `target`, `device`, `source`, `native`, `attempts` and `cause`.
A binding makes its native error from this record.

| Code | Meaning |
| --- | --- |
| `bigip.protocol.invalid-request` | The request is malformed, or the input of the operation is not valid. |
| `bigip.protocol.version` | The protocol version is an integer other than 1. |
| `bigip.protocol.operation` | This version does not have the operation. |
| `bigip.protocol.too-large` | The request is larger than 16 MiB. |
| `bigip.read.failed` | The connection or the read failed. The class comes from the cause when available. |
| `bigip.protocol.denied` | The role of the account does not permit the request. |
| `bigip.protocol.unauthenticated` | The password of the account has expired. |
| `bigip.device.identity-changed` | The identity of the appliance changed during the read. |
| `bigip.edit.refused` | A draft refused a change. |
| `bigip.deploy.blocked` | A check refused the deployment. The message gives each reason. |

The host binding also reports failures such as an unavailable native library,
a cancelled request, a transport error or a reply it cannot decode.

The [estate deployment guide](../../../docs/guides/estate-deployment.md) describes
`estate_preview_drivers` and `estate_rehearse`. `estate_rehearse` operates on all hosts.

A raw operation (`rest_inspect`, `rest_inventory`, `profile_timing_sample`, `connection_sample`, `rrd_history`, the reads of a
declared application, `tmsh_read` and `tmsh_change`) and `estate_preview_drivers` connect to a
device. They operate only on a native host, on the drivers that the program gives to the call. A
request never has the settings of a connection.
The [coverage page](../../coverage.md#native-binding-entry-points) lists all the
operations, with the function that each binding has for them.


## RRD history

The `rrd_history` operation takes `dataset` (`cpu`, `memory`, `throughput`
or `connections`), `start` and `end` in positive Unix seconds, and a
positive `resolution` in seconds. Rows fall in the interval `(start, end]`.
The native driver validates the request before contacting the appliance and
checks the physical member and running build before and after the read.

The reply contains `device`, `read_started_at_ms` (Unix milliseconds), and
`history`. The latter contains `query`, ordered `columns`,
`observed_step_seconds` (or null), and `rows`. Each row has `unix_seconds`
and `values` in column order. Unknown readings are null and zero is a
measured value.


For saved output, `rrd_history_decode` accepts the same selection as `query`
and the decoded text of one AVERAGE fetch as `output`. It returns the
`history` object without a device or read timestamp. It applies the same
size, column, cadence and row checks and performs no I/O.
