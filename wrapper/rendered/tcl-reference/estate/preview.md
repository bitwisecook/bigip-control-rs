# Estate preview

[Tcl estate](index.md) · [Protocol](../../protocol/estate-preview.md)

```tcl
$estate preview manifest ?observed?
```

Pass a manifest dictionary and an optional list of observed pairs. Each
pair contains an object `id` and an `observation`. The result is a list of
dependency-ordered steps. Inspect `id`, `action`, `reason`, `requires` and
`activation` on each step. Missing observations block affected changes.
