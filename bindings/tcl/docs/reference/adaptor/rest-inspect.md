# Adaptor rest_inspect

[Tcl adaptor](index.md) · [REST routes and methods](../../../../../reference/tcl/rest/index.html)

```tcl
$adaptor rest_inspect method route ?parameters? ?query?
```

Create the adaptor with an iControl REST driver. The method can be GET, HEAD or
OPTIONS, and the route must be in the catalogue. `parameters` supplies the
route segments in order. `query` supplies the native query options.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: rest Tcl -->

The reply has `status`, the repeated `headers`, `encoding` and `body`. A JSON
response becomes Tcl dictionaries, lists or scalars. Other responses are UTF-8
text or base64. If the device reports an error, the status and the body show it.
In a collection response, `items` contains the objects of the requested page.

If you must have portable typed properties and a classified response, use the
[managed observation](observe.md) instead.
