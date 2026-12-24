# ReplayInput

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../protocol/index.d.mts)

Captured profiler records, and the virtual server, iRule and event to select from them.

```ts
export interface ReplayInput {
  virtual_path: string;
  rule: string;
  event: string;
  records: string;
  /** Records arrive newest first when true. The default is false. */
  newest_first?: boolean;
}
```

## virtual_path

```ts
virtual_path: string;
```

## rule

```ts
rule: string;
```

## event

```ts
event: string;
```

## records

```ts
records: string;
```

## newest_first

```ts
newest_first?: boolean;
```

If this is true, the newest record is first. The default is false.

## Usage

Use qualified paths for the virtual server and the iRule, and the event name from the records. If the newest record is first, set `newest_first`.
