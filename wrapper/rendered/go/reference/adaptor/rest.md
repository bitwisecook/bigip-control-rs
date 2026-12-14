# Go iControl REST driver

[Go adaptor](index.md) · [REST method reference](../../../go-reference/rest/index.html)

Use `bigip.ReadDriver{Kind: bigip.RESTDriver}` with `Host`, `Username`
and `Password`. Set `Port` or `TimeoutSeconds` to override the defaults of
443 and 30 seconds. A nil `VerifyTLS` uses certificate verification.
Credentials travel to the bridge on standard input.


For an estate preview, bind this driver to the authority whose writer
matches the identified device. [PreviewEstateWithDrivers](../estate/preview-with-drivers.md)

## Inspect a catalogued route

[Complete virtual-server REST script](../../../go-reference/rest/routes/mgmt-tm-ltm-virtual-fbc81f82d3/get.html)

The result preserves the native HTTP status, repeated header pairs and
body. Inspect the status and the response document. Use `Parameters`
for ordered template substitutions. GET, HEAD and OPTIONS are supported.
[REST routes and methods](../../../go-reference/rest/index.html)
