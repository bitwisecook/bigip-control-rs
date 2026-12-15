# Python IControlRest driver

[Python adaptor](index.md) · [REST method reference](../../../../../reference/python/rest/index.html)

```python
drivers.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)
```

The adaptor connects over HTTPS and verifies device identity at construction.
Use the identified writer when binding this driver to an estate authority.


[Observe a projection](observe.md) · [Preview an estate with drivers](../estate/preview-with-drivers.md)

## Inspect a catalogued route

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: rest Python -->

The result preserves the native HTTP status, repeated header pairs and
body. Inspect the status and the response document. Use `parameters`
for ordered template substitutions. GET, HEAD and OPTIONS are supported.
[REST routes and methods](../../../../../reference/python/rest/index.html)

The bound route lives on the existing adaptor session. Pass ordered
resource keys to `get`, `head` or `options`. Use `select` for field
names, `top` for a first-page limit and `query` for other native options.
The response exposes `status`, repeated `headers`, raw `content`, `text`
and `json()`. For common objects, prefer the [managed properties](../../adaptor.md#managed-object-handles).
