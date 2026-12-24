# PlanStep

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../protocol/index.d.mts)

One planned change and the objects that must be ready first.

```ts
export interface PlanStep {
  id: ObjectId;
  requires: ObjectId[];
  activation: boolean;
}
```

## id

```ts
id: ObjectId;
```

## requires

```ts
requires: ObjectId[];
```

## activation

```ts
activation: boolean;
```

## Usage

Before an activation step, make sure that all the objects in `requires` are ready.

## Related reference

[`ObjectId`](../adaptor/object-id.md)
