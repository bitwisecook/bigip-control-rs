# ::bigip::plan_application

[Tcl applications](index.md) · [Protocol](../../protocol/application-plan.md)

```tcl
::bigip::plan_application release ?executable?
```

Pass a [release dictionary](release.md). The result identifies the application
and its blue and green revisions. `stages` contains ordered allocations and
estate steps. This command builds the plan in memory.
