# Decode a saved rule timing response

Send `profile_timing_decode` with two input fields. `rule` is the qualified
rule path. `document` is the original JSON body text from that rule's stats
endpoint. Pass the original text so the host JSON decoder cannot round a
large counter before Rust sees it.

The result has a rule `path`, an optional `generation`, a list of event
rows and a `warning` field that is null for a saved body. Rows are ordered
by event name and priority. Each row has optional execution, failure,
abort and cycle counters. Counters are decimal strings on the wire, and
the native APIs expose the host language's integer type. Missing counters
are null. A reported minimum of zero is preserved as zero.

Each timing row reports aggregate measurements for an event handler.
The decoder requires a rule stats response and checks that every row
belongs to the requested rule. Duplicate event and priority pairs and
malformed responses produce `invalid_request`.

[Sample stats body](../../../fixtures/profiler/rule-timing.json) · [Python example](../../python/docs/profiling.md)
· [Go example](../../go/docs/index.md#decode-a-saved-timing-response) · [Tcl example](../../tcl/docs/reference/profiler.md#decode-a-saved-timing-response)
· [JavaScript example](../../js/README.md#decode-a-saved-timing-response) · [TypeScript example](../../js/typescript.md#decode-a-saved-timing-response)
· [Ruby example](../../ruby/examples/timing.rb) · [Browser example](../../wasm/README.md#decode-a-saved-timing-response)
· [C example](../../c/docs/index.md#decode-a-saved-timing-response) · [C++ example](../../cpp/docs/index.md#decode-a-saved-timing-response)
· [Java example](../../java/docs/index.md#decode-a-saved-timing-response)

## Sample connected timing

`profile_timing_sample` takes a native iControl REST `driver` and a qualified
`rule` path. The result contains `device` (member, version and build) and
`timing` (the same event rows and an optional appliance warning).

The driver verifies the appliance before and after the stats GET.
A changed identity returns `wrong_device` and discards the sample.
Role failures retain their classification. This operation is read-only
and requires a native host.

[Python](../../python/docs/profiling.md#sample-timing-from-a-connected-rule) ·
[Go](../../go/docs/index.md#sample-timing-from-a-connected-rule) ·
[Tcl](../../tcl/docs/reference/profiler.md#sample-timing-from-a-connected-rule) ·
[JavaScript](../../js/README.md#sample-timing-from-a-connected-rule) ·
[TypeScript](../../js/typescript.md#sample-timing-from-a-connected-rule) ·
[Ruby](../../ruby/examples/sample_timing.rb) ·
[C](../../c/docs/index.md#sample-timing-from-a-connected-rule) ·
[C++](../../cpp/docs/index.md#sample-timing-from-a-connected-rule) ·
[Java](../../java/docs/index.md#sample-timing-from-a-connected-rule)
