# Checked object lifecycle

[Stack manual](README.md) · [Lifecycle API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/lifecycle/index.html) · [Managed appliance](managed-appliance.md)

Lifecycle translates the desired state and the observations into one planned
transition of an object. Each transition carries the exact observation that it
depends on, and a way to reverse it. Lifecycle shows the plan even when writes
are disabled.

## Observe and plan

| Observation | What the planner can conclude |
| --- | --- |
| `Unknown` | The observation is incomplete. Examples are denied reads, missing projections and unmatched error shapes. |
| `Absent` | The driver verified absence. A fenced create must also have an authoritative absence epoch. |
| `VersionedAbsent` | Absence with an epoch that changes across create and delete cycles. |
| `Present` | A revision, the owner when it is known, and the projected value. An inverse update or recreate must have a complete before-image that can be restored, and the necessary ownership. |

A `CheckedChange` wraps the object identity, the current observation, the
owner and the requested change. `operations()` supplies one of these pairs:

- `Create` with `Delete`
- `Delete` with `Create(before)`
- `Update(after)` with `Update(before)`

The qualification of the backend sets which property or collection commands
implement both directions. If a borrowed object is observed in the necessary
state, it can satisfy a dependency. The owner keeps the rights to change that
object.

For iRule attachments on a virtual server, plan an add, delete or replace-all
as an exact ordered replacement. The original ordered list is its inverse. The
appliance layer finds an edit that is already satisfied before submission.

Other collections can use operations for each entry or a replacement of the
full list. Qualify the operation shape for each kind, version and driver.
[Attachment planner](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/appliance/struct.Appliance.html#method.plan_attachment_edit)

## Preview the forward and inverse operations

This example calculates a plan only. The versioned absence in the example is
fixture data. A managed driver must get it from the configuration authority.

[Rust example](../../crates/bigip-control/docs/stack-examples.md#checked-object-lifecycle)

## Fences and before-images

`cooperative_fence()` derives an identity from the object and its
authoritative observation. Thus writers that cooperate, but compete for the
same change, derive the same fence.

A qualified backend puts the fence creation in the queue before the change. It
makes sure that both acknowledgements are in one transaction and in the
correct order. The backend also owns the lifetime of the initial observation,
the absence epochs, the fence retention and the readback after the commit. A
fence controls only the writers that use it. Native mechanisms that change the
configuration independently continue to change the observed state.

Use a projection that is specific to the kind and that can be restored. These
limits apply:

- Subcollections must have their own captured membership and values.
- Secret or write-only fields can make a recreate incomplete.
- Remove the fields that occur only in responses.

Record these limits before the preflight. A device generation, a hash of the
tmsh content or an archive timestamp alone does not give protection at commit
time.
[Write safety](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rest-workspace-sync.md#write-safety)

## Reconciliation

After a failed or interrupted exchange, use the same writer, identity and
initial observation. A compile rejection is definitive for the qualified
transaction response. If a commit is uncertain, observe the object before you
submit again.

| Outcome | Meaning |
| --- | --- |
| `Unchanged` | The first read already matched the request. |
| `Applied` | The change is complete and verified. |
| `Reconciled` | The readback matches after a submission, but the final status of the transaction is not available. |
| `Superseded` | The transaction is complete, but the readback is different. |

Keep the original diagnostic, even if compensation also has an error.
[Appliance outcomes](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/appliance/enum.Outcome.html)

The qualification table for production keeps native writes disabled. The
[scripted appliance tests](../../crates/bigip-device/tests/appliance.rs) show
a conflict, a role denial, a compile failure, a cancellation and a commit
recovery. They use isolated fixture capabilities. For a full rollback
rehearsal, use the [application fixture](application.md#rehearse-a-canary).
