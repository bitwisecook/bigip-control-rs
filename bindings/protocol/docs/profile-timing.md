# Decode a saved rule timing response

Send `profile_timing_decode` with two input fields. `rule` is the full path of the
iRule. `document` is the original text of the JSON body from the statistics
endpoint of that iRule. Do not decode the text first, because the JSON decoder of
the host can round a large counter.

The result has the `path` of the iRule, a list of event rows and a `warning`. It can
also have a `generation`. For a saved body, `warning` is null. The rows are in order
of event name and priority.

Each row contains the totals for one event handler. It can have counters for
executions, failures, aborts and cycles. Each counter is a decimal string in the
response, and an integer in the native APIs. A missing counter is null, and is not
the same as zero.

The operation returns `invalid_request` if the response is malformed or is not a
statistics response. It returns the same error if a row is for a different iRule, or
if two rows have the same event and priority.

[Sample stats body](../../../fixtures/profiler/rule-timing.json) · [Python example](../../python/docs/profiling.md)
· [Go example](../../go/docs/index.md#decode-a-saved-timing-response) · [Tcl example](../../tcl/docs/reference/profiler.md#decode-a-saved-timing-response)
· [JavaScript example](../../js/README.md#decode-a-saved-timing-response) · [TypeScript example](../../js/typescript.md#decode-a-saved-timing-response)
· [Ruby example](../../ruby/examples/profile/timing.rb) · [Browser example](../../wasm/README.md#decode-a-saved-timing-response)
· [C example](../../c/docs/index.md#decode-a-saved-timing-response) · [C++ example](../../cpp/docs/index.md#decode-a-saved-timing-response)
· [Java example](../../java/docs/index.md#decode-a-saved-timing-response)

## Sample connected timing

Send `profile_timing_sample` with a native iControl REST `driver` and the full path
of the iRule in `rule`. The result contains `device` (member, version and build) and
`timing`. The timing has the same event rows, and a warning if the appliance gives
one.

The driver reads the identity of the appliance before and after the statistics. If
the identity changed, the operation returns `wrong_device` and no sample. If the
role of the account does not let it read the statistics, the error has the class of
that failure. This operation only reads, and operates only on a native host.

[Python](../../python/docs/profiling.md#sample-timing-from-a-connected-rule) ·
[Go](../../go/docs/index.md#sample-timing-from-a-connected-rule) ·
[Tcl](../../tcl/docs/reference/profiler.md#sample-timing-from-a-connected-rule) ·
[JavaScript](../../js/README.md#sample-timing-from-a-connected-rule) ·
[TypeScript](../../js/typescript.md#sample-timing-from-a-connected-rule) ·
[Ruby](../../ruby/examples/profile/sample_timing.rb) ·
[C](../../c/docs/index.md#sample-timing-from-a-connected-rule) ·
[C++](../../cpp/docs/index.md#sample-timing-from-a-connected-rule) ·
[Java](../../java/docs/index.md#sample-timing-from-a-connected-rule)
