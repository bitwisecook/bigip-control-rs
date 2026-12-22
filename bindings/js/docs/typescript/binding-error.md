# BindingError

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../errors.d.mts)

The library rejected an operation. A reply that is not valid is an ordinary `Error`.

```ts
export class BindingError extends Error {
  readonly code: string;
  readonly detail: DeclaredFailure | null;
  readonly record: Record<string, unknown> | null;
  constructor(
    code: string, message: string, detail?: DeclaredFailure | null,
    options?: { cause?: unknown; record?: Record<string, unknown> },
  );
}
```

## code

The namespaced code of the [taxonomy](../../../../docs/design/errors.md#one-taxonomy), such as
`bigip.read.failed`. The inherited `message` gives the details.

## detail

Fields of the error, or null. Only the operations on declared applications give them.

## record

The whole error as the library gave it, or null. It has the class, the delivery and the retry
advice of the taxonomy.

## cause

The error of your exchange, if it failed during the operation.

[Protocol errors](../../../protocol/docs/README.md#errors)
