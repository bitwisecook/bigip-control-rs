# Count scoped persistence records

Call ``Device/persistenceCount(_:)`` through a protected tmsh driver. Select a
client address, a node address or an exact member of a fully qualified pool.
An omitted route domain and an explicit route domain of zero are distinct.

```swift
import BigipAdaptor

if let address = IPAddress("2001:db8::1") {
    let count = try await device.persistenceCount(
        .poolMember(pool: "/Tenant/App/web", address: address, routeDomain: 0, port: 8443)
    )
    print(count.device.member, count.records)
}
```

The ``PersistenceCount`` gives the physical member, running build, query and
host read time. An incomplete reply throws a typed integrity error. Cancel
the Swift task to end the read.
