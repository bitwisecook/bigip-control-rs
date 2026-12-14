# Python managed adaptor

[Python manual](../python.md) · [Driver coverage](../coverage.md)

The public modules are `f5orchestrator.adaptor` for operations and managed
values, and `f5orchestrator.drivers` for driver options.

```python
import sys
from f5orchestrator import adaptor, drivers

snapshot = adaptor.Adaptor(driver=drivers.SCF(sys.argv[1]))
virtual = adaptor.ObjectId(
    authority="east",
    partition="Common",
    kind=adaptor.ObjectKind.VIRTUAL,
    name="/Common/checkout",
)
view = snapshot.observe(virtual, fields=("destination", "pool"))
if view.state is adaptor.ObservationState.PRESENT and view.destination:
    print(view.destination.address, view.destination.route_domain, view.destination.port)
```

Choose the backend at construction and keep the same observation calls.

| Driver | Options |
| --- | --- |
| `drivers.SCF(path)` | An SCF file. |
| `drivers.UCS(path, passphrase=None)` | A UCS archive and its optional passphrase. |
| `drivers.QKView(path)` | A supported QKView archive. |
| `drivers.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)` | HTTPS credentials and connection settings. A managed read opens a connection and verifies the device identity. |
| `drivers.TMSH(drivers.SSH(host, username, password, known_hosts, port=22))` | Read through SSH with the supplied host-key store. |
| `drivers.TMSH(drivers.IControlRest(...))` | Read through the REST utility carrier. This requires permission to run the qualified tmsh command. |

## Managed values

- `ObjectId` contains an authority, partition, `ObjectKind` and qualified name.
- `Observation` contains a typed `ObservationState`, optional revision and
  owner, and a dictionary of the requested fields. `destination` exposes the
  same native `Endpoint` used by the graph API, including `ipaddress` for IP
  addresses.
- `DriverError` carries a diagnostic in its message and provides
  `classification` and `delivery` when the REST layer supplies them.

Select supported properties from the [driver coverage table](../coverage.md).
An unavailable projection produces `ObservationState.UNKNOWN`.
