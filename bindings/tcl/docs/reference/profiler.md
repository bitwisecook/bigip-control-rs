# Tcl profiler

[Tcl API reference](index.md) · [Profiling inputs and output](../../../../docs/guides/profiling.md)

Create a client with `::bigip::Profiler new ?bridge?`.

- `$profiler replay capture` takes the virtual path, iRule, event and profiler log records. See the [replay input and output](../../../protocol/docs/profile-replay.md).
- `$profiler disassemble record` takes a bytecode record and returns instructions and source ranges. See the [disassembly input and output](../../../protocol/docs/profile-disassemble.md).
- `$profiler parse_timing rule document` decodes the JSON body of a saved
  rule stats response. Event timing rows expose Tcl integers with an empty
  value for each missing counter.

## Decode a saved timing response

Run `tclsh bindings/tcl/examples/timing.tcl /Common/checkout fixtures/profiler/rule-timing.json`
with the native package on `TCLLIBPATH`. The output gives the event, execution
count, minimum cycles and abort count. A dash means the counter was absent.

<!-- example: source bindings/tcl/examples/timing.tcl -->

## Sample timing from a connected rule

With the native package on `TCLLIBPATH`, set `BIGIP_HOST`, `BIGIP_USERNAME`
and `BIGIP_PASSWORD`. Run `tclsh bindings/tcl/examples/sample_timing.tcl /Common/checkout`.
The managed rule's `sample_timing` method returns a TclOO sample with the
verified device, appliance warning and event counters.

<!-- example: source bindings/tcl/examples/sample_timing.tcl -->

## Replay a profile log

Pass the virtual path, iRule path, event and a profiler log file as four arguments.

```tcl
package require bigip::binding 2.0
if {$argc != 4} {error "usage: tclsh replay.tcl virtual rule event records.txt"}
lassign $argv virtual rule event path
set file [open $path r]
try {
    set records [read $file]
} finally {
    close $file
}
set profiler [::bigip::Profiler new]
try {
    set capture [::bigip::Capture new [dict create virtual_path $virtual rule $rule event $event records $records]]
    try {
        set replay [$profiler replay $capture]
        foreach frame [$replay frames] {
            puts [list [$frame frame] [$frame subject] [$frame first_line] [$frame last_line]]
        }
    } finally {
        $capture destroy
    }
} finally {
    $profiler destroy
}
```
