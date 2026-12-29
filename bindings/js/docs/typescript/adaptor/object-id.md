# ObjectId

[TypeScript manual](../../../typescript.md#api-reference)
· [Native ObjectId definition](../../../../../typescript-api/interfaces/ObjectId.html)
· [Type declaration](../../../adaptor/object.mts)

An `ObjectId` is the wire identity of one object in a plan or
observation. Preserve all three fields when you correlate a result.
REST and tmsh spell request paths differently. The identity records
the native name in its owning authority.

## authority

A string for the [authority](../../../../../docs/glossary.rst#term-Authority)
that owns the object. In a checkout preview, `east` and `dns` identify
different authorities.

## kind

A catalogue path, such as `ltm/pool` or `gtm/wideip/a`. Keep the
whole kind. A virtual server and a pool can share a name.

## name

The native object name. In `/Common/checkout-backend`, `Common` is
the partition. With `/Tenant/App/backend`, `Tenant` is the partition
and `App` is a folder.

<a id="object-id-diagram"></a>

<!-- diagram: linked observation-flow -->

![An explicit load returns evidence for an object identity. The key stays with that evidence.](../../../../../docs/guides/observation-flow.svg)

## Usage

Use all fields when constructing a key for a lookup table. This
example stores a pool name and its associated action:

<a id="store-an-action-by-identity"></a>

<!-- example-links: dynamic-wire-object-id -->

```typescript
import type { ObjectId } from "bigip-control";

const target: ObjectId = { authority: "east", kind: "ltm/pool", name: "/Common/checkout-backend" };
const actions = new Map<string, string>();
actions.set(JSON.stringify([target.authority, target.kind, target.name]), "create");
console.log([...actions.values()][0]);
```

Expect `create`. The [complete preview program](../estate/preview-step.md#run-the-checked-input)
returns this identity in its first step. For parsed partition and folder
fields, use [EstateObjectId.path](../../../../../typescript-api/classes/EstateObjectId.html#path)
from the high-level estate API.

[Native naming and ownership](../../../../../docs/design/naming.md#identity)
