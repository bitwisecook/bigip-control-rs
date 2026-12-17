# WeightedTarget

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../application/index.d.mts)

Target and its part of the traffic in basis points.

```ts
export interface WeightedTarget {
  target: ObjectId;
  /** 10,000 basis points equals 100 percent. */
  basis_points: number;
}
```

## target

```ts
target: ObjectId;
```

## basis_points

```ts
basis_points: number;
```

10,000 basis points equals 100 percent.

## Usage

A target with 500 basis points receives 5 percent of traffic.

## Related reference

[`ObjectId`](../adaptor/object-id.md)
