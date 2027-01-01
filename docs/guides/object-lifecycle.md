# Checked object lifecycle

[Stack manual](README.md) · [Lifecycle API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/lifecycle/index.html) · [Managed appliance](managed-appliance.md)

Lifecycle translates the desired state and the observations into one planned
transition of an object. Each transition carries the exact observation that it
depends on, and a way to reverse it. Lifecycle shows the plan even when writes
are disabled.

## Check the baseline before you change it

Read the current state and make the draft. Inspect the preview and its [inverse](../glossary.rst#term-Inverse). Submit only the reviewed change through a checked transaction. Keep the run handle if the reply is uncertain.

<a id="guide-object-lifecycle-flow-diagram"></a>

<!-- diagram: linked observation-flow -->

![The source returns observations. The desired draft and its baseline feed the preview. Execution requires explicit admission.](observation-flow.svg)

[Layer design](../design/layers.md#virtual-transactions) · [Python transaction workflow](../../bindings/python/docs/adaptor.md#admit-the-change-and-wait-for-its-outcome) · [Diagram source](observation-flow.dot)

<a id="guide-object-lifecycle-flow-example"></a>

Run the Python fixture with the binding installed. The unknown pool observation blocks the preview. The fixture that refuses publication restores the pool to versioned absence.

```bash
python bindings/python/examples/estate/observed_object.py
```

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
[Transaction preview](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/blocking/struct.Transaction.html#method.preview)

## Preview the forward and inverse operations

This example calculates a plan only. The versioned absence in the example is
fixture data. A managed driver must get it from the configuration authority.

[Rust example](../../crates/control/docs/stack-examples.md#checked-object-lifecycle)

A client SSL profile with TLS 1.3 needs a cipher group. BIG-IP refuses a clear of
`cipher-group` while `options` has no `no-tlsv1.3`, and a clear of `options` that
removes `no-tlsv1.3` from a profile without a cipher group. The run is then
`refused`, with the message `01b40001:3`, and nothing changes. Set
`cipher-group` in the same transaction, or keep `no-tlsv1.3`.

A new server SSL profile encrypts, but it does not check the certificate of the
server, because `peer-cert-mode` is `ignore`. For the check, set these fields in one
transaction:

- `peer-cert-mode` to `require`
- `ca-file` to the file with the certificate authorities that you trust
- `authenticate-name` to the name that the certificate of the server must have
- `server-name` to the name that the BIG-IP sends to the server, if the server
  selects its certificate by name

The BIG-IP refuses every server if `peer-cert-mode` is `require` and `ca-file` is
`none`. The name matches if it is in the subject alternative names or in the common
name of the certificate, also when the alternative names have only another name. With
`peer-cert-mode ignore`, the BIG-IP does not check the name.

Keep `untrusted-cert-response-control` and `expire-cert-response-control` at `drop`.
With `ignore`, the BIG-IP continues with an untrusted or an expired certificate. An
untrusted certificate that it accepts also has no check of its name, so the preview
then has the warning `bigip.preview.unchecked-name`.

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

A committed run and its revert each leave their fence on the device: a data group
with a name that starts with `bigip_fence_`, in the partition of the change. BIG-IP
does not delete a partition that has one. To remove the fences, call `recover()`
with the same journal, 300 seconds or more after the last commit. The fence of a
run that is in doubt stays, because a late commit is still possible.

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
| `Committed` | An attempt of this run committed. |
| `Satisfied` | Readback matches the requested state. The run has no attributed commit or new ownership. |
| `InDoubt` | The run may have had an effect. Use the existing run to recover it. |
| `LostRace` | An attempt from another run won. |

A run can end `InDoubt` with `bigip.load.unstable`, because another writer
changed the configuration during each read. Call `adaptor.recover()`, which
continues the run. If the run was a change with the activation `copy` and it
stopped before the switch, traffic is still on the original. The same change in
a new run uses the unfinished copy.

BIG-IP makes a change of a WAF policy in a task. A run ends `InDoubt` with
`bigip.waf.bulk-running` when the task did not end in 120 seconds, for example
because another program also uses the WAF service. The change or the revert has
not failed. Call `adaptor.recover()` later: it reads the same task again, and does
not send the change again. A task that failed with an error gives the state `refused`
with `bigip.waf.bulk-failed`. If BIG-IP gives no error, or no longer has the task, the
run is `committed` only when the device shows the whole change. If not, it stays `InDoubt`
with `bigip.waf.bulk-unknown`: read the policy, and then close the run.

A revert gives a WAF signature its settings back. BIG-IP also counts the changes of
a signature in its `revision`, and a revert is one more change.

After a change of a WAF policy with the activation `copy`, the rules of the LTM
policies name the copy. A transaction can still name the original in the
`actions` of such a rule. The rule then keeps the copy, and the preview has the
warning `bigip.copy.kept` with both names. The same is true for a
virtual server whose transaction names the original Access profile. Thus the same
transaction can be applied again and changes nothing. To give the original its traffic again, revert
the run that made the switch.

After the switch, traffic does not use the original. An edit that names the original then
has the blocker `bigip.copy.superseded`. To change the copy under the name of the original,
call `follow_copies` on the transaction before its load. The preview has the warning
`bigip.copy.followed` with both names. `device.present_copy` reads the key of the copy and
its version, which changes with each change of the copy. It gives no value if traffic uses
the original. The two calls have the same names in each language, in the style of the
language: `followCopies` and `presentCopy` in Java, Kotlin, Swift and Node.js, and
`FollowCopies` and `PresentCopy` in Go.

A WAF policy cannot change through a copy while a device group of the device has
`asm-sync` enabled. The preview then has the blocker `bigip.copy.synchronised`, and
nothing is sent. The WAF synchronisation of BIG-IP can replace the copy on the other
unit with a policy that has default values, which blocks other requests. Disable
`asm-sync` in the device group first, and keep it disabled while traffic uses a
copy. If the setting cannot be read, the blocker is `bigip.copy.sync-unread`, and
its message has the reason.

A WAF policy that traffic uses cannot change with the activation `in-place` there
either, also not in a stage of all units. The blockers are
`bigip.activation.synchronised` and `bigip.activation.sync-unread`. BIG-IP can load
the old policy of another unit minutes after a commit that read back right. A revert
of a change in place also goes in place, and is not refused if `asm-sync` was enabled
after the change. Read the policy on each unit again after the synchronisation.

`adaptor.recover()` also removes the fences of each ended run, 300 seconds after
its last unit committed. This includes a run that was refused or stopped after
some of its units committed. Until then, a fence of the run stays on the device.

A run can end while its request for a device lock has no reply. The lock can then
still arrive on the device, where it refuses other runs with `bigip.lock.held`.
`adaptor.recover()` gives such a lock up. Without it, another program takes the lock
over 300 seconds after its expiry, if the clocks of the two programs agree.

For a run that did not commit or is in doubt, the `cause` of `run.status()` and
of each status that `adaptor.recover()` gives is the error that says why.

After a revert, look at the `cause` too. It has the code `bigip.revert.gone` when
the device no longer shows an object or an entry that the reverted run made. The
message names each one. The state is still `committed` or `satisfied`. Another
writer removed the entry, or BIG-IP keeps it under another name: then remove it
yourself.

While BIG-IP still works on a commit, it can hold the read of its transaction for
about 60 seconds, so `adaptor.recover()` can take a minute or more. If the run is
then still in doubt, call it again later.

If the answer to a change of an iApp service or an iApps LX block is lost, the run
stays in doubt, and each later change of the device gets `bigip.lock.held`. A person
can end the run:

```rust,ignore
let review = run.review(&call)?;
// Show review.present, and wait until review.close_after.
run.close(&call, &review.digest, "engineer", "the service is there")?;
```

`close` changes nothing on the device. If the instance is there, `adopt` gives it an
owner before the next change. For an iApps LX block, `review.present` has each block
with the same name and template, and another program can have made one of them.

Keep the original diagnostic, even if compensation also has an error.
[Commit outcomes](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/blocking/struct.CommitOutcome.html) · [Run states](../../crates/execution/src/lib.rs)

For a full rollback
rehearsal, use the [application fixture](application.md#rehearse-a-canary).
