# Python managed adaptor

[Python manual](index.md) · [Driver coverage](../../coverage.md)

`bigip_control.adaptor` has the operations and the managed values.
`bigip_control.transport` has the driver options.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

Select the driver when you build the adaptor. The read calls are the same for all
drivers.

| Driver | Options |
| --- | --- |
| `transport.SCF(path)` | An SCF file. |
| `transport.UCS(path, passphrase=None)` | A UCS archive and its optional passphrase. |
| `transport.QKView(path)` | A supported QKView archive. |
| `transport.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)` | HTTPS credentials and connection settings. The adaptor connects and reads the device identity at construction. |
| `transport.TMSH(transport.SSH(host, username, password, known_hosts, port=22))` | Read through SSH, with the known-hosts file that you give. |
| `transport.TMSH(transport.IControlRest(...))` | Read through the iControl REST utility endpoint. The account must have permission to run the tmsh command. |

## Managed object handles

Get a handle with `appliance.virtual_server(path)`, `appliance.pool(path)`,
`appliance.rule(path)` or `appliance.monitor(path)`. The object path must be fully
qualified. Each handle has an `id` for plans and a `path` to show. To use the
authority name of an estate, pass `authority="east"` to the adaptor.

- `virtual.destination` is an `Endpoint`. An IP address in it is a native
  `ipaddress` value.
- `virtual.pool` is a pool handle on the same connection. It is `None` if the
  driver confirms that the virtual server has no default pool.
- `virtual.rules` gives iRule handles. Each handle has a `source` property.
- `pool.members` gives the name of each member, with its endpoint if the driver
  can resolve it.
- `pool.configured_endpoints` reads the member names as endpoints. Each name must
  be an address or a DNS name.
- `pool.monitor_policy` and `pool.members` are independent reads.
- `monitor.interval` and `monitor.timeout` are integers in seconds.

Each access to a property is a read through the adaptor. If the driver cannot
establish the value, the property raises `ProjectionUnavailableError`. The error
holds the object identity, the requested property and the observation state.

## Use any tmsh component

`Adaptor.tmsh` reads any component, and a `bigip_control.driver.tmsh.Writer` changes the device. The
example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Run `python tmsh_change.py /Common/web "Web service"`.

<!-- example: source bindings/python/examples/driver/tmsh_change.py -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- A list or a tuple in the arguments is a list or a group of settings. A `SecretToken` is the
  place for a secret, and only SSH accepts it.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- A `ChangeError` has the `delivery`, which tells how far the change came.
- `tmsh.read` reads without an adaptor.

[Python API reference](../../../python-api/api/bigip_control.driver.tmsh.Writer.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Object support

| Object | Entry point | Native Python view |
| --- | --- | --- |
| Virtual server | `virtual_server(path)` | An endpoint, an optional linked pool and ordered iRule handles. |
| Pool | `pool(path)` | Named members with optional endpoints, and the monitor policy, in independent reads. |
| iRule | `rule(path)` | Source text. |
| TCP monitor | `monitor(path)` | Interval and timeout in seconds. |
| DNS pool | `dns_pool(path)` | Record type and server-qualified member names from configuration snapshots. |
| Wide IP | `wide_ip(path)` | Record type and linked DNS pools from configuration snapshots. |
| DNS server virtual, profile, WAF policy, firewall policy | `reference(kind, path)` | An identity for manifests and diagnostics. The drivers do not read its properties. |

## Native REST routes

With an iControl REST driver, select a catalogue route with
`appliance.rest[template]`. Call `get`, `head` or `options` with the path
parameters of the route. The response has the status, the headers, the bytes and
the decoded JSON.

<!-- example: rest Python -->

## Observation API

- `ObjectId` contains an authority, a kind in catalogue form, such as `ltm/pool`,
  and a qualified name. Its `partition` is the first folder of the name.
- `Observation` contains a typed `ObservationState`, an optional revision and
  owner, and a dictionary of the requested fields. Its `destination` is the same
  native `Endpoint` as in the graph API, with `ipaddress` values for IP addresses.
- `DriverError` has the diagnostic in its message. Its `code` is an [error code of
  the binding protocol](../../protocol/docs/README.md#errors). It also has
  `classification` and `delivery` if the REST layer supplies them.

The [driver coverage table](../../coverage.md) lists the properties that each
driver supports. If a projection is not available, the state is
`ObservationState.UNKNOWN`.
