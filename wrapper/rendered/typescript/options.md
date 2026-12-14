# Options

[TypeScript manual](../../js/typescript.md#api-reference) · [Declarations](../../js/index.d.mts)

Settings for launching the local bigip-control-bridge process.

```ts
export interface Options {
  /** Absolute executable path or program on PATH. Defaults to `bigip-control-bridge`. */
  executable?: string;
  /** Milliseconds allowed for the subprocess. Defaults to 30,000. */
  timeout?: number;
}
```

## executable

```ts
executable?: string;
```

Absolute executable path or program on PATH. Defaults to `bigip-control-bridge`.

## timeout

```ts
timeout?: number;
```

Milliseconds allowed for the subprocess. Defaults to 30,000.

## Usage

Select the bigip-control-bridge executable and the subprocess deadline in milliseconds.
