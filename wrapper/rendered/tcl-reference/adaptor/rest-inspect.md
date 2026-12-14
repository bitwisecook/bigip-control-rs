# ::bigip::rest_inspect

[Tcl adaptor](index.md) · [REST routes and methods](../rest/index.html)

```tcl
::bigip::rest_inspect input ?executable?
```

Pass a dictionary with a native REST `driver`, `method`, and the catalogued
`route`. The client accepts GET, HEAD and OPTIONS. Use `parameters` to bind
route segments in order and `query` to pass native query options.

```tcl
package require bigip::binding
set driver [dict create kind rest host ltm.example.net username reader password $password]
set reply [::bigip::rest_inspect [dict create driver $driver method GET \
    route /mgmt/tm/ltm/virtual \
    query [dict create {$select} name,partition,destination,pool {$top} 10]]]
puts [dict get $reply status]
```

The reply holds `status`, repeated `headers`, `encoding` and `body`.
JSON responses become Tcl dictionaries, lists or scalars. Other responses
are returned as UTF-8 text or base64. Inspect native status and the body for
appliance errors. With a collection response, `items` contains the objects
returned in the requested page.

Use the [managed observation](observe.md) when you need portable typed
properties and checked response classification.
