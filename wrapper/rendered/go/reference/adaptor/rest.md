# Go iControl REST driver

[Go adaptor](index.md) · [REST method reference](../../../tcl-reference/rest/index.html)

Use `bigip.ReadDriver{Kind: bigip.RESTDriver}` with `Host`, `Username`
and `Password`. Set `Port` or `TimeoutSeconds` to override the defaults of
443 and 30 seconds. A nil `VerifyTLS` uses certificate verification.
Credentials travel to the bridge on standard input.

```go
driver := bigip.ReadDriver{
    Kind: bigip.RESTDriver, Host: "ltm.example.net",
    Username: "reader", Password: password,
}
```

For an estate preview, bind this driver to the authority whose writer
matches the identified device. [PreviewEstateWithDrivers](../estate/preview-with-drivers.md)

## Inspect a catalogued route

```go
reply, err := client.InspectREST(ctx, bigip.RESTInspection{
    Driver: driver, Method: "GET", Route: "/mgmt/tm/ltm/virtual",
    Query: map[string]string{"$select": "name,partition,destination,pool", "$top": "10"},
})
```

The result preserves the native HTTP status, repeated header pairs and
body. Inspect the status and the response document. Use `Parameters`
for ordered template substitutions. GET, HEAD and OPTIONS are supported.
[REST routes and methods](../../../tcl-reference/rest/index.html)
