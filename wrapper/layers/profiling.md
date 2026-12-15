# Profiling and diagnostics

[Stack manual](README.md) · [Profiler API](../rendered/rust-api/tcl_bigip_rest/profile/index.md) · [Editor profiler](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-irule-profiler-v1.md#use-the-read-only-profiler)

Choose the measurement based on the question. The profiler combines
separate inputs. Keep the source and limits of each input visible when
interpreting a chart.

| Source | What it supports |
| --- | --- |
| Rule `timing` counters | Cumulative per-event invocations, failures and cycle counters, with comparable sample deltas when device, rule revision and interval are valid. Cycle averages are noisy, and the observed minimum field is unreliable. |
| Connection table | Client and origin tuple mapping, connection state and leg-specific counters. |
| Captured rule-profiler log | Event/command and opcode ordering, reconstructed stacks, counts and incomplete or unattributed records. Log timestamps represent record send times. |
| Matching captured bytecode | Instruction listing, operands, branch targets and half-open source byte ranges. A uniquely replayed path supplies instruction counts and branch percentages. |
| Independently timed request or packet observations | Request, response and leg latency when correlation and clock uncertainty are known. Timing needs event/packet timestamps or instrumented clocks. |

## Read and replay

Decode a saved rule stats body in Rust, Python, Go, Tcl, JavaScript,
TypeScript, Ruby or browser WebAssembly. Supply its original JSON text and
the qualified rule path to preserve large counters and check that the event
rows belong to that rule.
[Saved timing examples](../rendered/protocol/profile-timing.md)

Use only an authorised host for live reads. A timing series checks device
identity around sampling. Delta calculations reject incomparable or
reset counters. When rendering a series, show the measured interval and
retain counters as decimal strings where they may exceed JavaScript's safe
integer range.

```sh
f5-query profile timing /Common/example --host bigip.example.net --samples 12
f5-query profile connections 443 --host bigip.example.net
```

Replay a saved trace with the virtual, rule and event that produced it.
Record ordering needs to match the capture. Add `--bytecode` for an exact
matching handler record, or disassemble a record alone.

```sh
f5-query profile replay \
  --file wrapper/examples/branch-trace.txt \
  --virtual-path /Common/__tcl_lsp_probe_fu21_s1_vs_b \
  --rule /Common/__tcl_lsp_probe_fu21_s1_branch --event HTTP_REQUEST
```

## Interpret visualisations

- Flame graphs based on profiler replay show counts and stack nesting.
  Their width represents observations aggregated by stack.
- Branch percentages use exact-path evaluations as the denominator. Keep
  ambiguous, incomplete and unmatched events outside that denominator and
  report their counts. Render a zero for a known untaken arm and leave
  branches without observations unlabelled.
- The editor's opcode navigation selects the mapped source range from the
  captured handler. A linked source file can highlight opcode rows on
  selection. Edited ranges remain marked, and lost ranges open the capture.
- Sequence diagrams can show event order and connection legs. Cross-device
  latency needs correlation keys, calibrated clock offsets and uncertainty.
  Connection counters and profiler send timestamps cannot supply it.

The importer uses the captured 21.1.0.1 opcode table. A matching source
digest and comparable capture scope are required before associating counts
with a source range. BIG-IP 21.1.0.1 supports one active profiler per appliance. Expiry is
per TMM. Stop the profiler before deleting it if you need its records.
