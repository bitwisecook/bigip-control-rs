# Read device RRD history

Read a bounded device-wide history from a verified BIG-IP member.

Use `RestDriver.rrdHistory(_:providers:)` with a ``RRDQuery`` for CPU, TMM
memory, throughput, or connections. Set an exclusive start, an inclusive end,
and a requested archive resolution. Use whole-second dates. The trusted REST
connection must have access to the device's shell utility.

The resulting ``RRDSample`` owns its values, carries the physical member and
software build, and reports the observed interval when the rows establish one.
Each ``RRDRow`` lists two optional numbers in the sample's column order.
Unknown consolidated cells are `nil` and an observed zero is `0`.
Cancelling the Swift task ends the wait.
