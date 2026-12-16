# Options

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts)

Settings for the local bigip-control-bridge process.

```ts
export interface Options {
  /** Absolute executable path or program on PATH. Defaults to `bigip-control-bridge`. */
  executable?: string;
  /** Milliseconds allowed for the process. By default there is no limit. */
  timeout?: number;
}
```

## executable

```ts
executable?: string;
```

Absolute path of the executable, or a program on PATH. The default is `bigip-control-bridge`.

## timeout

```ts
timeout?: number;
```

Timeout of the process in milliseconds. By default there is no limit, because
each driver has its own. One read can use more than one request, so it can
continue for longer than the timeout of the driver.

## Usage

Pass these options to `invoke` or `createClient`. They apply to each request.
