# Tcl profiler

[Tcl API reference](index.md) · [Profiling inputs and output](../../layers/profiling.md)

Create a client with `::bigip::Profiler new ?bridge?`.

- `$profiler replay capture` takes the virtual path, iRule, event and profiler log records. See the [replay input and output](../protocol/profile-replay.md).
- `$profiler disassemble record` takes a bytecode record and returns instructions and source ranges. See the [disassembly input and output](../protocol/profile-disassemble.md).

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
