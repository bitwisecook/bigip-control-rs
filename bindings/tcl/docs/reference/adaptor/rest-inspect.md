# RestDriver route

[Tcl adaptor](index.md) · [REST routes and methods](../../../../../reference/tcl/rest/index.html)

```tcl
set route [$driver route template ?-providers providers? ?-timeout ms?]
$route get|head|options ?parameters? ?query?
```

The route must be in the catalogue. `parameters` gives the path segments in order, and `query`
gives the native query options. A route only reads.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`tclsh bindings/tcl/examples/driver/inspect_rest.tcl GET '/mgmt/tm/ltm/pool/{resource-id}' /Common/web`.

<!-- example: source bindings/tcl/examples/driver/inspect_rest.tcl -->

The reply has `status`, the repeated `headers`, `encoding`, `body` and `bytes`. A JSON
response becomes Tcl dictionaries, lists or scalars. Other responses are UTF-8
text or base64. If the device reports an error, the status and the body show it.
In a collection response, `items` contains the objects of the requested page.

If you must have portable typed properties and a classified error, [load the object through
the adaptor](adaptor.md) instead.
