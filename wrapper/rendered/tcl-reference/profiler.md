# Tcl profiler

[Tcl API reference](index.md) · [Profiling inputs and output](../../layers/profiling.md)

Create a client with `::bigip::Profiler new ?bridge?`.

- `$profiler replay capture` takes the virtual path, iRule, event and profiler log records. See the [replay input and output](../protocol/profile-replay.md).
- `$profiler disassemble record` takes a bytecode record and returns instructions and source ranges. See the [disassembly input and output](../protocol/profile-disassemble.md).

```tcl
package require bigip::binding
set profiler [::bigip::Profiler new]
try {
    set replay [$profiler replay {virtual_path /Common/vip rule /Common/r event HTTP_REQUEST records {}}]
    puts [dict get $replay frames]
} finally {
    $profiler destroy
}
```
