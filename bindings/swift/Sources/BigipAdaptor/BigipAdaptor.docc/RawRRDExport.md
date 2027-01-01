# Export original RRD files

Use ``Device/rrdArchive(_:expected:provider:)`` to retrieve one original
device-wide RRD database. Supply a trusted ``RRDArchiveOrigin``, a fixed
``RRDArchiveRequest`` and a qualified ``RRDArchiveProvider``.

```swift
let request = RRDArchiveRequest(dataset: .cpu, maxBytes: 8 * 1024 * 1024)
let archive = try await device.rrdArchive(request, expected: origin, provider: provider)
print(archive.receipt.sha256, archive.data.count)
```

The provider binds its origin and archive reads to the same pinned,
authenticated appliance. It verifies read authority, resolves the canonical
file for the exact build, opens a regular file without following a symlink
and checks its size on the opened object. Supply an immutable consistent
snapshot or a descriptor protected by verified coordination with the writer.
The stock REST history reader returns consolidated rows. Raw file export
requires a separately qualified provider.

A provider supplies an asynchronous ``RRDArchiveStream``. The SDK asks for
at most 64 KiB per read and one sentinel byte at the byte ceiling to confirm
EOF. After EOF it obtains the ``RRDArchiveReceipt`` and closes the stream.
After a failure it closes any stream already opened. Bound the provider's
own I/O. Cancelling the Swift task prevents publication and the SDK closes
an opened stream after the in-flight provider callback returns.

The SDK verifies the authority, physical member, build and boot before and
after transfer, then checks the consistency evidence, dataset, byte count,
SHA-256 and file header. The ``RRDArchive`` owns its original bytes as
`Data` and its verified receipt after the native handle is freed.
