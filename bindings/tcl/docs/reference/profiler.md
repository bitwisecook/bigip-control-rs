# Tcl profiler

[Tcl API reference](index.md) · [Profiling inputs and output](../../../../docs/guides/profiling.md)

Create a client with `::bigip::Profiler new ?client?`.

- `$profiler replay capture` reads the virtual server path, iRule, event and profiler log records. See the [replay input and output](../../../protocol/docs/profile-replay.md).
- `$profiler disassemble record` reads a bytecode record and returns instructions and source ranges. See the [disassembly input and output](../../../protocol/docs/profile-disassemble.md).
- `$profiler parse_timing rule document` decodes the JSON body of a saved rule
  stats response. The counters of each event are Tcl integers. A counter that is
  not in the response is an empty value.

## Decode a saved timing response

Add the native package to `TCLLIBPATH`. Then run
`tclsh bindings/tcl/examples/profile/timing.tcl /Common/checkout fixtures/profiler/rule-timing.json`.
The output gives the event, the execution count, the minimum cycles and the abort
count. A dash shows that the counter is not in the response.

<!-- example: source bindings/tcl/examples/profile/timing.tcl -->

## Sample timing from a connected rule

Add the native package to `TCLLIBPATH`. Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.
Then run `tclsh bindings/tcl/examples/profile/sample_timing.tcl /Common/checkout`.

`$driver sample_timing rule` of a `RestDriver` returns a TclOO sample. The sample
has the device identity, the warning from the device and the event counters. The
library compares the device identity before and after the read.

<!-- example: source bindings/tcl/examples/profile/sample_timing.tcl -->

## Replay a profile log

Pass four arguments: the virtual server path, the iRule path, the event and a
profiler log file.

```tcl
package require bigip::binding 2.0
if {$argc != 4} {error "usage: tclsh replay.tcl virtual rule event records.txt"}
lassign $argv virtual rule event path
# Read the recorded lines from a file.
set file [open $path r]
try {
    set records [read $file]
} finally {
    close $file
}
set profiler [::bigip::Profiler new]
try {
    # Name the virtual server, the iRule and the event of the record.
    set capture [::bigip::Capture new [dict create virtual_path $virtual rule $rule event $event records $records]]
    try {
        # Make the profile, and show each call with its first and last line.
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
