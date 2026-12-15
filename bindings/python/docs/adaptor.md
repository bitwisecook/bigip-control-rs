# Python managed adaptor

[Python manual](index.md) · [Driver coverage](../../coverage.md)

The public modules are `f5orchestrator.adaptor` for operations and managed
values, and `f5orchestrator.drivers` for driver options.

<!-- example: source bindings/python/examples/observe.py -->

Choose the backend at construction and keep the same observation calls.

| Driver | Options |
| --- | --- |
| `drivers.SCF(path)` | An SCF file. |
| `drivers.UCS(path, passphrase=None)` | A UCS archive and its optional passphrase. |
| `drivers.QKView(path)` | A supported QKView archive. |
| `drivers.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)` | HTTPS credentials and connection settings. A managed read opens a connection and verifies the device identity. |
| `drivers.TMSH(drivers.SSH(host, username, password, known_hosts, port=22))` | Read through SSH with the supplied host-key store. |
| `drivers.TMSH(drivers.IControlRest(...))` | Read through the REST utility carrier. This requires permission to run the qualified tmsh command. |

## Managed object handles

Use `appliance.virtual_server(path)`, `appliance.pool(path)`, `appliance.rule(path)`
or `appliance.monitor(path)` with a fully qualified object path. Each handle
has an `id` for plans and a `path` for display. Pass `authority="east"` at
adaptor construction to use the estate's authority name.

- `virtual.destination` is an `Endpoint` with a native `ipaddress` value for IPs.
- `virtual.pool` is a pool handle on the same connection, or `None` if the
  driver confirms the virtual has no default pool.
- `virtual.rules` provides iRule handles with a `source` property.
- `pool.monitor_policy` and `pool.members` are independent reads. The
  available member projection depends on the driver.
- `monitor.interval` and `monitor.timeout` are integers in seconds.

Accessing a property reads it through the bound adaptor.
`ProjectionUnavailableError` carries the object identity, requested
property and observation state when the driver cannot establish a value.

## Object support

| Object | Entry point | Native Python view |
| --- | --- | --- |
| Virtual server | `virtual_server(path)` | An endpoint, optional linked pool and ordered iRule handles. |
| Pool | `pool(path)` | Endpoint members and monitor policy, each read independently. |
| iRule | `rule(path)` | Source text. |
| TCP monitor | `monitor(path)` | Interval and timeout in seconds. |
| DNS pool | `dns_pool(path)` | Record type and server-qualified member names from configuration snapshots. |
| Wide IP | `wide_ip(path)` | Record type and linked DNS pools from configuration snapshots. |
| DNS server virtual, profile, WAF policy, firewall policy | `reference(kind, path)` | A bound identity for manifests and diagnostics. Managed properties are unqualified. |

## Native REST routes

After connecting an iControl REST driver, select a catalogue route with
`appliance.rest[template]`. Call `get`, `head` or `options` with its path
parameters, then use the response's status, headers, bytes or decoded JSON.

<!-- example: rest Python -->

## Observation API

- `ObjectId` contains an authority, partition, `ObjectKind` and qualified name.
- `Observation` contains a typed `ObservationState`, optional revision and
  owner, and a dictionary of the requested fields. `destination` exposes the
  same native `Endpoint` used by the graph API, including `ipaddress` for IP
  addresses.
- `DriverError` carries a diagnostic in its message and provides
  `classification` and `delivery` when the REST layer supplies them.

Select supported properties from the [driver coverage table](../../coverage.md).
An unavailable projection produces `ObservationState.UNKNOWN`.
