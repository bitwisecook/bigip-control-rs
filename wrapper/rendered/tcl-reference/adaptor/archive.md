# Tcl archive drivers

[Tcl adaptor](index.md)

Use `kind archive` with a `path` and `format` of `scf`, `ucs` or
`qkview`. Supply `passphrase` for an encrypted UCS when needed.
Archive drivers provide read-only projections and lack a live writer identity.

```tcl
set driver [dict create kind archive format qkview path checkout.qkview]
```

Select supported fields through [observe](observe.md).
