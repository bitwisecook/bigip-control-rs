# ObjectId

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../adaptor/index.d.mts)

Managed identity. It is the same for REST and tmsh, which spell paths differently.

```ts
export interface ObjectId {
  authority: string;
  partition: string;
  kind: ObjectKind;
  name: string;
}
```

## authority

```ts
authority: string;
```

## partition

```ts
partition: string;
```

## kind

```ts
kind: ObjectKind;
```

## name

```ts
name: string;
```

## Usage

The four fields together identify one object. For example, a pool can have authority `east`, partition `Common`, kind `pool` and name `/Common/checkout-backend`.
