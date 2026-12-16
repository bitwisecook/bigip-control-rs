# BindingError

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts)

The library rejected an operation. A process or JSON failure is an ordinary `Error`.

```ts
export class BindingError extends Error {
  /** Machine-readable rejection code. Inspect the inherited message for context. */
  readonly code: string;
  constructor(code: string, message: string);
}
```

## code

```ts
readonly code: string;
```

Machine-readable rejection code. The inherited message gives the details.

## constructor

```ts
constructor(code: string, message: string);
```

## Usage

The code shows that the failure is a [protocol error](../../../protocol/docs/README.md#errors) and not a process failure. The inherited `message` contains the diagnostic.
