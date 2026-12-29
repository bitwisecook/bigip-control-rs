# Profiling and diagnostics

[Stack manual](README.md) · [Profiler API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/profile/index.html) · [Editor profiler](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-irule-profiler-v1.md#use-the-read-only-profiler)

Select the measurement that answers your question. The profiler combines
separate inputs. When you interpret a chart, keep the source and the limits of
each input visible.

| Source | What it supports |
| --- | --- |
| Rule `timing` counters | Cumulative invocations, failures and cycle counters for each event. You can compare sample deltas when the device, the rule revision and the interval are valid. Cycle averages are noisy, and the field for the observed minimum is not reliable. |
| Connection table | The map from client tuple to origin tuple, the connection state and the counters of each leg. |
| Captured log of the rule profiler | The order of events, commands and opcodes, reconstructed stacks, counts, and incomplete or unattributed records. A log timestamp is the time when the record was sent. |
| Captured bytecode that matches | The instruction list, operands, branch targets and half-open source byte ranges. A path that replays in only one way supplies instruction counts and branch percentages. |
| Request or packet observations with independent times | Request, response and leg latency, when the correlation and the clock uncertainty are known. Timing must have event or packet timestamps, or instrumented clocks. |

## Compare profile configuration with observed events

A virtual server lists the profiles attached to each side of the connection.
The event trace records which handlers ran for the captured request. Use
both when you investigate a difference between two virtual servers. The
[traffic-map HTTPS observations](https://github.com/bitwisecook/bigip-traffic-map/blob/7c3e8494cdb112b413f45801376494491c4caf23f20660163c87c8c765f378fd/observations/trafficmap-lab-019.md)
show two requests on the same BIG-IP build. Both used frontend TLS. Only the
case with backend TLS recorded `SERVERSSL_HANDSHAKE` after
`SERVER_CONNECTED` and before `HTTP_RESPONSE`. Use the recorded build,
profile contexts and request conditions when comparing other traces.

## Match the source to the diagnostic

Use a timing response for counters. Use a capture for replay. Use a bytecode export for disassembly. Start with a saved response when you need to test the parser.

<a id="guide-profiling-flow-diagram"></a>

<!-- diagram: linked profiling-flow -->

![A native timing reply or capture enters the profiler. The binding exposes the report values.](profiling-flow.svg)

[Python profiling examples](../../bindings/python/docs/profiling.md) · [Diagram source](profiling-flow.dot)

<a id="guide-profiling-flow-example"></a>

Run the Python decoder with the binding installed. It prints the HTTP_REQUEST event and its counter. A dash marks an omitted value.

```bash
python bindings/python/examples/profile/timing.py /Common/checkout fixtures/profiler/rule-timing.json
```

## Read and replay

All language bindings decode a saved body of rule statistics. Supply its
original JSON, which keeps large counters exact. Also supply the qualified
rule path, so that the decoder can make sure that the event rows belong to
that rule.
[Saved timing examples](../../bindings/protocol/docs/profile-timing.md)

Do live reads only on an authorised host. A timing series examines the device
identity before and after the samples. The calculation of deltas rejects
counters that were reset or that you cannot compare. When you draw a series,
show the measured interval. Keep counters as decimal strings where they can be
larger than the safe integer range of JavaScript.

```sh
f5-query profile timing /Common/example --host bigip.example.net --samples 12
f5-query profile connections 443 --host bigip.example.net
```

Replay a saved trace with the virtual server, the rule and the event that made
it. The order of the records must match the capture. Add `--bytecode` for a
handler record that matches exactly, or disassemble a record alone.

```sh
f5-query profile replay \
  --file fixtures/profiler/branch-trace.txt \
  --virtual-path /Common/checkout_vs \
  --rule /Common/checkout_branch --event HTTP_REQUEST
```

## Interpret visualisations

- **Flame graphs** from a profiler replay show counts and stack nesting. Their
  width represents the number of observations for each stack.
- **Branch percentages** use evaluations with an exact path as the
  denominator. Keep ambiguous, incomplete and unmatched events out of that
  denominator, and report their counts. Show a zero for a known arm that was
  not taken. Do not put a label on branches without observations.
- **Opcode navigation** in the editor selects the mapped source range from the
  captured handler. In a linked source file, a selection can highlight the
  opcode rows. Edited ranges stay marked, and lost ranges open the capture.
- **Sequence diagrams** can show the order of events and the connection legs.
  Latency across devices must have correlation keys, calibrated clock offsets
  and uncertainty. Connection counters and profiler send timestamps cannot
  supply it.

The importer uses the captured opcode table of BIG-IP 21.1.0.1. Before you
connect counts to a source range, make sure that the source digest matches.
The capture scope must also be comparable.

BIG-IP 21.1.0.1 supports one active profiler on each device. Expiry applies to
each TMM. If you must have the records of a profiler, stop it before you
delete it.
