# Adaptor rest_inspect

[Tcl adaptor](index.md) · [REST routes and methods](../rest/index.html)

```tcl
$adaptor rest_inspect method route ?parameters? ?query?
```

Create the adaptor with an iControl REST driver. It accepts GET, HEAD and OPTIONS with a catalogued route. Use `parameters` to bind
route segments in order and `query` to pass native query options.

```tcl
package require bigip::binding
set driver [::bigip::IControlRest new [dict create host ltm.example.net username reader password $password]]
set adaptor [::bigip::Adaptor new $driver]
set reply [$adaptor rest_inspect GET \
    /mgmt/tm/ltm/virtual {} \
    [dict create {$select} name,partition,destination,pool {$top} 10]]
puts [dict get $reply status]
```

The reply holds `status`, repeated `headers`, `encoding` and `body`.
JSON responses become Tcl dictionaries, lists or scalars. Other responses
are returned as UTF-8 text or base64. Inspect native status and the body for
appliance errors. With a collection response, `items` contains the objects
returned in the requested page.

Use the [managed observation](observe.md) when you need portable typed
properties and checked response classification.
