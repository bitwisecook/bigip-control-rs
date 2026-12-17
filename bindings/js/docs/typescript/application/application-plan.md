# ApplicationPlan

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../application/index.d.mts)

Ordered stages of a canary or blue/green release.

```ts
export interface ApplicationPlan {
  application: string;
  blue_revision: string;
  green_revision: string;
  stages: Array<{
    stage: number;
    promotion: boolean;
    estate_revision: string;
    allocations: Record<string, { ingress: ObjectId; before: WeightedTarget[]; after: WeightedTarget[] }>;
    steps: PlanStep[];
  }>;
}
```

## application

```ts
application: string;
```

## blue_revision

```ts
blue_revision: string;
```

## green_revision

```ts
green_revision: string;
```

## stages

```ts
stages: Array<{
    stage: number;
    promotion: boolean;
    estate_revision: string;
    allocations: Record<string, { ingress: ObjectId; before: WeightedTarget[]; after: WeightedTarget[] }>;
    steps: PlanStep[];
  }>;
```

## Usage

Each stage has its number, promotion flag, estate revision, site allocations and ordered changes. For a release example, see the [application plan operation](../../../../protocol/docs/application-plan.md).

## Related reference

[`ObjectId`](../adaptor/object-id.md) · [`PlanStep`](../estate/plan-step.md) · [`WeightedTarget`](weighted-target.md)
