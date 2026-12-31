# Stream a verified encrypted UCS

Pass a previously acknowledged archive's basename, size and SHA-256 digest
in an ``EncryptedUCSRequest``. Use the reviewed physical member identifier
and TMOS version and build from the same appliance. The device's logical
authority name cannot identify the physical member.

```swift
let staging = EncryptedUCSStaging(file: privateFile)
let receipt = try await device.downloadEncryptedUCS(
    request, maxBytes: archiveBudget, into: staging
)
try privateFile.close()
// Publish the verified staging file and keep its receipt.
```

The SDK uses verified iControl REST and checks the physical member before
and after reading. It checks the encrypted prefix and streams bounded parts.
After validating the size and SHA-256 digest, it flushes staging and returns
an ``EncryptedUCSReceipt``.

Create the staging file with private permissions before starting the call.
Close and discard staging on error, including cancellation. Custom staging
can supply synchronous write and flush closures. Keep their I/O bounded
because cancellation waits for the current closure to return.
