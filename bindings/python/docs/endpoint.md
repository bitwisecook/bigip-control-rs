# Endpoint

[Python manual](index.md#api-reference)

The destination of a virtual server or the endpoint of a pool member, in the configuration values of an estate manifest. An IP address has an `ipaddress` type from the standard library.

## Example

```python
from bigip_control import Endpoint

endpoint = Endpoint.parse("/Common/App/[2001:db8::10%7]:443")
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
