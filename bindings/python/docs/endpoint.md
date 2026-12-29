# Endpoint

[Python manual](index.md#api-reference) · [Native `Endpoint`](../../../python-api/api/bigip_control.Endpoint.html#bigip_control.Endpoint) · [Native types](../../../docs/design/native-types.md)

The destination of a virtual server or the endpoint of a pool member, in the configuration values of an estate manifest. An IP address has an `ipaddress` type from the standard library.

<a id="endpoint-origin-diagram"></a>

<!-- diagram: linked python-interpret-input -->

![An endpoint string enters Endpoint.parse. Python returns a typed endpoint or an error.](../../../docs/guides/python-interpret-input.svg)

## Parse an IPv6 listener

Run this example with the Python package installed. It prints the IPv6
address, route domain 7, port 443 and the folder `/Common/App`.

<a id="endpoint-example"></a>

<!-- example-links: endpoint -->

```python
from bigip_control import Endpoint

# Parse an IPv6 address in a folder, with route domain 7 and port 443.
endpoint = Endpoint.parse("/Common/App/[2001:db8::10%7]:443")
# Each part has its own Python type. The address is an IPv6Address.
print(endpoint.address, endpoint.route_domain, endpoint.port, endpoint.folder)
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
