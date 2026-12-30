# Read audit and LTM log evidence

Decode native audit and LTM log bytes from a verified BIG-IP member.

Use a separate reader for each member and log file. Supply ordered chunks
of at most 16 KiB with the host's receipt time. The transport delivers the
bytes and reports any break in continuity.

```swift
import BigipAdaptor

let origin = LogReader.Origin(
    source: .ltm, authority: authority, member: member,
    version: version, build: build)
let reader = try LogReader(origin: origin)
defer { reader.close() }

let batch = try reader.push(bytes, receivedAt: receivedAt)
```

Look at each evidence row's kind and use an exact pool or member key,
when present, to scope a fresh observation. The batch keeps its evidence
after the reader closes.

When the stream loses continuity, call ``LogReader/interrupted(receivedAt:)``
and reconcile the affected source. Resume at a fresh record boundary.
