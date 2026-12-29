# iControl REST protocol

[Stack manual](README.md) · [iControl REST endpoint reference](https://clouddocs.f5.com/api/icontrol-rest/) · [REST API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/driver/rest/index.html)

`RestDriver` takes an HTTP exchange and uses operation-specific decoders for
native iControl REST. It keeps native paths, statuses and transaction IDs.
The adaptor owns managed names and desired state.

## Use native REST at the driver boundary

Inspect a native route when the managed model does not expose the detail you need. Read the response status before interpreting its body. Use the [adaptor](../glossary.rst#term-Adaptor) for typed objects and the checked executor for managed changes.

<a id="guide-rest-protocol-flow-diagram"></a>

<!-- diagram: linked control-layers -->

![The adaptor chooses a REST driver operation. The transport carries it. The result returns through the driver.](control-layers.svg)

[Driver contract](../design/workspace.md#driver-and-transport-contracts) · [Python REST route workflow](../../bindings/python/docs/reference/adaptor/rest.md#inspect-a-catalogued-route) · [Diagram source](control-layers.dot)

## Catalogued v21 reads

`driver::rest::routes::RouteCatalogue::v21()` gives the paths and templates in the
[REST catalogue](../../reference/tcl/rest/index.html). To read a resource:

1. Find the canonical path.
2. Bind the unescaped resource keys in path order.
3. Give the native query options separately.

The target release, the provisioned modules and the credentials set which
paths are available.

A route has statistics, an example or a readiness answer if the appliance gives
them. `EndpointPath::stats`, `example` and `available` give these paths.

`RestDriver::inspect_endpoint` gives the status, repeated headers and bytes for
GET, HEAD or OPTIONS. It returns the device's HTTP status even when the status
indicates failure. Each character in a header value represents one byte using
ISO 8859-1. A caller with a reviewed member and build can use
`RestDriver::inspect_pinned` to check that identity before accepting the reply.
The protocol and the native C and Python bindings use this check.

The typed adaptor reads validate the named object and device identity. A view
records which fields and collections it could read. Use the typed view to
interpret pool members and monitor policy.

[Rust example](../../crates/control/docs/stack-examples.md#icontrol-rest-protocol)

## Operations

| Family | Driver or adaptor path |
| --- | --- |
| Identity | `RestDriver::appliance_identity` and `verify_appliance` check the local member and running build. |
| Objects and collections | Bind routes through the catalogue. `RestDriver::get_named` verifies a named response and positive absence evidence. The adaptor projects managed fields to a typed view. |
| Changes | `Device::transaction` stages, previews, qualifies and commits managed changes. The executor records possible delivery and verifies readback. |
| Transactions | The native REST driver can open a transaction, stage changes and submit it. The checked executor owns the journal and recovery. |
| Statistics | The adaptor joins typed samples to the configuration view. |
| Artefacts | The device file session validates available carriers and roles. Encrypted UCS saves over REST need explicit save approval, a secret resolver and verified HTTPS. |

## Permit changes

Use the device transaction API for a managed change. Review its footprint and
supply the approvals required by the plan. The native driver reports responses
and delivery for callers that send raw requests. The caller owns qualification,
save requirements and readback for raw changes.

## How to classify answers

Native failures retain the HTTP status, message ID, class and delivery in
`Problem`. Use the class to distinguish a refusal from an unavailable device.
A raw 404 can describe an absent object, an unknown endpoint or missing
statistics. A checked object read needs positive absence evidence before it
reports `Absent`.

## Read retries

The driver retries eligible reads using the call deadline and the operation's
retry class. A read retry cannot settle a sent write by itself.

Use the original authority and attempt when recovering an uncertain submission.
Readback can settle the outcome without sending the change twice.

[Readback and reconciliation](object-lifecycle.md#reconciliation)
