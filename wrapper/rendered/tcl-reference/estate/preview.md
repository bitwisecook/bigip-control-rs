# ::bigip::preview_estate

[Tcl estate](index.md) · [Protocol](../../protocol/estate-preview.md)

```tcl
::bigip::preview_estate input ?executable?
```

Pass a dictionary with `manifest` and optional `observed` pairs. Each
pair contains an object `id` and an `observation`. The result is a list of
dependency-ordered steps. Inspect `id`, `action`, `reason`, `requires` and
`activation` on each step. Missing observations block affected changes.
