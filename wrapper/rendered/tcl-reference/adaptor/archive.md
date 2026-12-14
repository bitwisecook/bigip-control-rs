# Tcl archive drivers

[Tcl adaptor](index.md)

Use `SCF new path`, `UCS new path` or `QKView new path`. Pass an options
dictionary with `passphrase` for an encrypted UCS when needed.
Use `::bigip::Archive new format path ?options?` if the format is known
only at runtime. Archive drivers provide read-only projections and lack a live writer identity.

```tcl
set driver [::bigip::QKView new checkout.qkview]
```

Select supported fields through [observe](observe.md).
