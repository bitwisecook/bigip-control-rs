# Endpoint

[Python manual](index.md#api-reference)

The destination of a virtual server or the endpoint of a pool member. An IP address has an `ipaddress` type from the standard library.

## Example

```python
from bigip_control import Graph

graph = Graph.from_scf("""
ltm pool /Common/backend {
    monitor min 1 of { /Common/tcp /Common/https }
    members { /Common/192.0.2.20:8443 { } }
}
ltm virtual /Common/checkout {
    destination /Common/192.0.2.10:443
    pool /Common/backend
}
""", authority="east")
vs = graph.virtual_server("/Common/checkout")

endpoint = vs.destination
if endpoint is not None:
    print(endpoint.address, endpoint.route_domain, endpoint.port)
```

## address

```python
address: IPv4Address | IPv6Address | str
```

An `IPv4Address`, an `IPv6Address`, or a string for an address that is not an IP address.

## folder

```python
folder: str | None
```

Partition or folder prefix, or `None` if the endpoint text has none.

## route_domain

```python
route_domain: int | None
```

Numeric route domain, or `None` if the endpoint text has none.

## port

```python
port: int | None
```

Numeric port, or `None` if there is none. The value for a wildcard can be zero. `port_spelling` gives the original text.

## port_spelling

```python
port_spelling: str | None
```

Original text of the port, or `None` if the endpoint has no port.
