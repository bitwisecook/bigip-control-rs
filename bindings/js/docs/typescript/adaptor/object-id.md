# ObjectId

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../adaptor/index.d.mts)

Key of an object. It is the same for REST and tmsh, which spell paths differently.

```ts
export interface ObjectId {
  authority: string;
  kind: string;
  name: string;
}
```

## authority

```ts
authority: string;
```

## kind

```ts
kind: string;
```

The kind in catalogue form, such as `ltm/pool` or `gtm/wideip/a`.

## name

```ts
name: string;
```

## Usage

The three fields together identify one object. For example, a pool can have authority `east`, kind `ltm/pool` and name `/Common/checkout-backend`. The partition is the first folder of the name.
