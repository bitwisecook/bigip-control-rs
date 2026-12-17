# Python IControlRest driver

[Python adaptor](index.md) · [REST method reference](../../../../../reference/python/rest/index.html)

```python
transport.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)
```

The adaptor connects through HTTPS and reads the device identity at construction.
`timeout` is in seconds. If you use this driver for an estate authority, the writer of
the authority must be the identity of the device.

[Observe a projection](observe.md) · [Preview an estate with drivers](../estate/preview-with-drivers.md)

## Inspect a catalogued route

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: rest Python -->

The result has the native HTTP status, the header pairs and the body. A header name
can occur more than one time. Examine the status before you use the body.
`parameters` gives the values for the route template, in order. Only GET, HEAD and
OPTIONS are available.
[REST routes and methods](../../../../../reference/python/rest/index.html)

A bound route uses the connection of the adaptor. Pass the resource keys to `get`,
`head` or `options`, in order.

- `select` gives the field names.
- `top` limits the number of items on the first page.
- `query` gives the other native options.

The response has `status`, `headers`, the raw `content`, `text` and `json()`. For
common objects, use the [managed properties](../../adaptor.md#managed-object-handles)
instead.
