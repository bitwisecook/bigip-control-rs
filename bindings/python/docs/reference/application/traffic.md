# Move traffic with your own strategy

[Python applications](index.md) · [Release planning](../../../../../docs/design/planning.md) · [Extend an estate](../estate/extension.md)

`bigip_control.release` has the two parts of a release that a program can replace:

| Part | Knows | Gives |
| --- | --- | --- |
| Strategy | The scopes, such as a site, and the share of green now | The stages |
| `TrafficControl` | The objects of one device | The edits that make one share, and the share that the device has |

A share is the part of the traffic that green has, in basis points. 10000 is all.

The example moves the traffic of two peers with the ratios of two pool members. It uses
simulated devices.

<!-- example: source bindings/python/examples/orchestrator/traffic.py -->

[Python API reference](../../../../../python-api/api/bigip_control.release.TrafficControl.html)

## Give the stages

`traffic_stages(view, strategy)` takes a `BlueGreen`, a `Canary`, a list of stages from
another planner, or a function that gets the view and returns the list. It refuses a
stage without a change, a scope that is not in the view, and a share that is not a
multiple of the `granularity`.

If traffic cannot move at a scope, give the reason in `excluded`. An example is DNS that
gives one address for the two revisions. The library does not find this reason itself. A
stage that names the scope is refused.

## Make one stage

`EstateTransaction.use_traffic_stage(stage, scopes, control)` drafts the stage. `scopes`
maps each scope to its devices, and all of them change in one stage. The estate stage
has the name of the release stage, and exactly these devices.

- The control edits a draft. The stage refuses an edit of an object that `resources`
  does not name.
- The preview and the prepare call `share` with what each device has. If it is not the
  share from before the stage or after it, the error is `bigip.release.changed`.
- If `share` returns `None` or raises, the stage stops. Python prints the exception
  through `sys.unraisablehook`.

`Estate.parallel(limit)` sets how many devices of a stage prepare at one time.

## Continue after a restart

`EstateStatus.release_stage` has the number of the stage, the version of the control,
and the shares. After `Estate.recover`, put the last share in the `green` field of its
scope, and get the remaining stages.
