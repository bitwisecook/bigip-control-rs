# Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in
one declaration. The device creates, replaces or deletes the application as a
unit. F5 calls this API an early access feature, so a later version can behave
differently.

| Operation | Input | Result |
| --- | --- | --- |
| `declared_plan` | `previous` and `desired` | The changes between two declarations |
| `declared_applications` | None | The paths of the applications on a device |
| `declared_application` | `application` | One application as it is now, or `null` |
| `declared_check` | `previous` and `desired` | What prevents the plan on a device |
| `declared_compare` | `declaration` and `response` | The differences between a declaration and a saved response |
| `declared_rehearse` | `previous`, `desired`, and optionally `current` and `fault` | The result of the change on a device in memory |

`declared_plan` and `declared_compare` open no connection, so they are also
available in a browser. `declared_rehearse` opens no connection, but needs a native
library. The other operations run on the REST driver that the program gives to the call.

The driver uses `/mgmt/shared/declarative/app-service`. Early builds had the same
service at a different address, and the driver does not support them.

Use the checked workload transaction to submit a declaration. The draft uses
the observed application as its baseline. Load the baseline and review the
preview before committing with a durable journal.

## Declaration

```json
{
  "name": "shop",
  "partition": "Common",
  "resources": [
    {"kind": "tm:ltm:pool", "properties": {"name": "web", "members": [{"name": "192.0.2.10:80"}]}}
  ]
}
```

The `kind` is the path of the iControl REST collection. The `properties` are the
body of a REST request for the object. The `name` is in the properties, usually without
a path. The device accepts an `ltm policy` only as a draft, so its name is a path below
the application: `Drafts/checkout`. A declaration cannot publish that draft. The device gets each other field of the declaration without a change.
`resources` can be empty in a replacement. That removes all the objects and keeps
the application. A plan to create an empty application is an error.

An object can also have two other fields beside `kind` and `properties`. The driver refuses
all others, because they can be properties in the wrong place:

- `fromData` gives the content of an iRule or of some file objects, as `text`, `base64` or
  a `url` that the device reads. It does not support certificates and keys. The device
  keeps the file that it made, also after a deletion.
- `serviceDiscovery` gives the sources of the members of a pool. The device needs the
  Service Discovery package.

The device does not report these fields, so the comparison has them as `not_reported`.
Use a token for a password in them too, and do not put a password in a `url`. No test on a device has proved these two fields
with this driver.

The operations refuse a declaration that the device would refuse, or would not do
completely. Examples are two objects with the same kind and name, and an object
in a different partition.

A field for a secret, such as `password`, contains a token such as
`{"secret": "checkout-probe"}` and never a value. A Rust program gives the driver a
resolver with `Appliance::with_secrets`, and the driver gets each value immediately
before it sends the request. The other languages cannot give a resolver yet, so a
token prevents the plan on a device. The device does not show the value of a secret,
so the comparison has that property as `not_reported`.

## Plan

A plan has an `action`: `create`, `replace`, `delete` or `unchanged`. `previous`
is `null` for a creation, and `desired` is `null` for a deletion. Each row of
`changes` has the kind and the name of an object, and `add`, `update`, `remove` or
`keep`. For an update, `properties` has the names of the fields that change.

`previous` must be the declaration that made the application. Keep that
declaration, because the device does not return it. To go back, exchange the two
declarations.

## Read and check

The device reports each object as it is now, with its read-only fields. It omits most
properties that have their default. Thus, if the answer does not confirm a property,
the driver reads the object by its own path, which gives all the values. The device
also reports the objects that it made itself, for example a node for a
pool member. It omits some objects from its answer, for example DNS objects. The
driver reads such an object by its own path.

The check compares the previous declaration with the device through the workload
codec. It verifies the management member and running build around the read.
When an application is listed but its objects cannot be read as a whole, the
comparison can use the individual objects and marks its coverage incomplete.
`ready` means the diagnostic has no blockers. Submission still requires
qualification of the checked workload transaction.

| Reason | Meaning |
| --- | --- |
| `unqualified` | No test has proved a write on this device and build. |
| `exists` | The plan creates an application that exists. |
| `absent` | The plan changes or deletes an application that does not exist. |
| `missing_partition` | The device would make the `partition`, and keep it after a deletion. |
| `missing_resource` | The application does not have this `resource` of the previous declaration. |
| `secret` | This resource has a protected input that requires a resolver. |

The `comparison` has the objects that are `missing` or `unexpected`, and each
property that the read did not confirm. The `doubt` of an `unconfirmed` property
is one of these:

| Doubt | Meaning |
| --- | --- |
| `not_reported` | The read does not contain the property. The device refuses an unknown property for most kinds, but ignores it for some, such as monitors. |
| `different` | The read has a different value. Another program changed it, or the device writes it in another form. |
| `additional` | The read has all the declared entries and also other entries. |
| `kept` | The plan omits a list that the previous declaration had, and the device kept its entries. To empty the list, declare it as `[]`. |

## Rehearse a change

`declared_rehearse` runs workload preflight, unit construction, receipt recording,
and readback through the Declarative API codec on a device in memory. Give
`current` to simulate an application that differs from the previous declaration.
The fault `refuse` leaves the application as it was. The fault `lose_response`
applies the change and returns an uncertain outcome with the observed application.
The rehearsal verifies how the client handles those outcomes. Real devices still
need their own build and workload qualification.

## Errors

If the declarations do not make a plan, the code is `invalid_request`. The error has a
`detail` with a `reason`, and the fields that identify the cause.

| Reason | Fields |
| --- | --- |
| `path`, `kind`, `properties`, `setting` | The `path`, `kind` or `field` that is not valid |
| `name`, `duplicate` | `kind` and `name` |
| `read_only` | `kind`, `name` and `property` |
| `partition` | `kind`, `name` and `partition` |
| `secret` | `kind`, `name` and `fault` |
| `response_kind` | `kind` and `declared` |
| `no_declaration` | None |
| `applications` | `previous` and `desired` |
| `settings`, `no_resources` | `application` |

If a change fails, the `detail` has the `application`, an `outcome` and the
`delivery`: `not-sent`, `answered` or `maybe-delivered`.

| Outcome | Meaning |
| --- | --- |
| `blocked` | The driver sent nothing. `blockers` has the reasons. |
| `not_sent` | The request did not leave. The application did not change. |
| `refused` | The device refused the change. |
| `uncertain` | The device possibly made the change. `observed` is the application after it, if the driver could read it. |

## Limits

- The device gives no revision for an application. Thus a check cannot find a
  change that comes after it.
- The reply to a change repeats the request. It does not prove the state of an
  object, so the driver reads the application again.
- For some kinds, the device creates the object but then cannot read the application,
  for example with a DNS monitor. Then `declared_application` gives an error. A check
  has the declaration, so the driver reads each declared object by its own path. The
  `comparison` is `incomplete`, because other objects can exist.
- The device can refuse a replacement although it accepted the creation. It refuses
  each replacement of an application that it cannot read. Then delete the application
  and create it again. The application does not work between the two changes.
- A replacement writes each object again, also an object with the action `keep`. A
  property that the declaration does not have gets the default of its type, and not the
  value of the parent profile or monitor. The object then does not follow its parent.
  Declare each value that is important, or delete the application and create it again.
- A replacement can need a property that a creation does not need, for example `source`,
  `mask` and `ipProtocol` of a virtual server. Always declare these properties.
- Do not use `null`. To remove entries, give an empty list. The device ignores
  `"enabled": false` and `"disabled": false`: use the opposite property with `true`.
  `vlans` without `vlansEnabled` means all VLANs except these.
- The device refuses an application name that contains the word `partition` in lower
  case.
- If another task runs on the device, such as an AS3 declaration, it can refuse a read
  or a change. Wait until the task is complete, and then try again.
- The driver does not use the onboarding service of this API, which deletes users, VLANs
  and addresses that its declaration does not have.
- BIG-IP 21.1.0.1 refuses `<`, `>` and `&` in the values of a declaration, for example
  in an iRule. Its message does not give the cause, so the error of the driver names
  the objects that contain these characters. Put such an object on the device with a
  different driver, and refer to it.
- In a list of objects, the device can put the folder of the application before the
  `name` of an entry. Then the record `www.example.com` of a data group becomes
  `shop/www.example.com`, and an iRule does not find it. The device accepts the change,
  but the comparison shows `records` as `different`. For a data group without values,
  give a list of names: `["www.example.com"]`. The device does not change those.
- The device makes some objects that are not in the declaration, such as the FQDN node of
  a server. A deletion can leave such an object in the partition.
- Some kinds cannot be in an application. For example, the device accepts a GTM data
  center, server or region only directly in `/Common`.
- The device changes its running configuration. The driver does not save it.

[Rust](../../../crates/control/docs/index.md#plan-a-declared-application) ·
[Python](../../python/docs/index.md#plan-a-declared-application) ·
[Go](../../go/docs/index.md#plan-a-declared-application) ·
[Tcl](../../tcl/docs/index.md#plan-a-declared-application) ·
[Ruby](../../ruby/docs/index.md#plan-a-declared-application) ·
[JavaScript](../../js/README.md#plan-a-declared-application) ·
[TypeScript](../../js/typescript.md#plan-a-declared-application) ·
[C](../../c/docs/index.md#plan-a-declared-application) ·
[C++](../../cpp/docs/index.md#plan-a-declared-application) ·
[Java](../../java/docs/index.md#plan-a-declared-application) ·
[WebAssembly](../../wasm/README.md#plan-a-declared-application)
