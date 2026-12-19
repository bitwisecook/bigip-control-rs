# Front door: adaptor, device, view and transaction

[Adaptor and drivers](index.md) · [Tcl manual](../../index.md) · [TclOO reference](../../../bigip.man)

Open an adaptor, get the device of an authority, load objects into a view, and change them
through a transaction. The transaction gives a durable run and its outcome. The
[layers](../../../../../docs/design/layers.md#sync-and-async-calls) page gives the design.

```tcl
package require bigip::binding 2.0

proc send {request} {
    # Send the request one time with your HTTP client, and return
    # [dict create status 200 headers {} body $bytes].
}

set adaptor [::bigip::Adaptor open [dict create east-a [list rest send -verify_tls 1]] \
    -providers [dict create secrets [::bigip::EnvSecretResolver]]]
try {
    set device [$adaptor device east-a]
    set pool [$device key ltm/pool /Common/checkout]
    set view [$device load -keys [list $pool]]
    puts [dict get $view objects $pool fields load-balancing-mode value]

    set tx [$device transaction -request-id change-1]
    $tx set $pool {members /Common/web1:80 ratio} 5
    $tx load
    puts [dict get [$tx preview] changes]
    set outcome [$tx commit]
    puts "run [[$outcome run] id]: committed [$outcome committed]"
} finally {
    $adaptor destroy
}
```

## Objects and values

| Object | Methods |
|---|---|
| `::bigip::Adaptor open profiles ?-providers p?` | `device authority`, `run id`, `recover` |
| Device | `authority`, `key kind path`, `load`, `transaction ?-request-id id? ?-owner owner?`, `restore stored`, `adopt keys`, `claims keys`, `relinquish keys` |
| Transaction | `set`, `clear`, `pending`, `add`, `delete`, `activation`, `converge`, `secret`, `stored`, `load`, `preview`, `check`, `accept_irreversible`, `forbid_irreversible`, `accept_ordered`, `qualify`, `submit`, `commit`, `prepare`, `set_hold_limit seconds`, `run`, `request_id` |
| Prepared | `run`, `preview`, `commit ?-timeout ms?`, `stop` |
| Run | `id`, `status`, `outcome ?-timeout ms?`, `stop` |
| Outcome | `committed`, `attempt`, `run`, `accept_irreversible`, `forbid_irreversible`, `accept_ordered`, `revert ?-timeout ms?` |

- **Ownership.** An object owns the objects that it gives. Destroy an object to free its
  handle and the objects that it owns. When the interpreter is deleted, the handles that
  stay are freed.
- **Profiles.** A dictionary from an authority to `{fixture device}`, `{tmsh device}`,
  `{rest command ?-verify_tls bool?}`, `{ordered profile ?profile ...?}` or
  `{archive name bytes}`. `fixture` is iControl REST of the fixture, and `tmsh` is tmsh of
  the fixture. The command of `rest` has the contract of
  [`RestDriver`](../../index.md#write-a-driver-in-tcl). An archive is read-only.
- **Ordered profile.** One device through more than one driver, in this order, such as
  `[list ordered [list tmsh $lab] [list fixture $lab]]`. Each part is a `fixture`, `tmsh`
  or `rest` profile: another part gives `bigip.profile.drivers`. A read uses the next
  driver only when the one before it did not send. A write goes through the first driver
  that carries the whole change. When no driver does, it runs as ordered groups.
- **Providers.** A dictionary. `journal` is a folder for a durable journal. Without it,
  the journal is in memory. `secrets` is a resolver, as in
  [Use secrets](../../index.md#use-secrets).
- **Key.** The list `{kind name}`, such as `{ltm/pool /Common/checkout}`.
- **View.** A dictionary with `authority`, `objects`, `differences` and `native`. `objects`
  maps each key to an observation: `key`, `source`, `presence`, `revision`, `fields`,
  `sources`, `differences` and `parts`. A field has its `state`, and a known field also has
  its `type` and its `value`. `native` is the view of the library, for `adopt -expected`.
  Its text is only a name: a view that you read back from text cannot be an expected view.
- **Adoption.** `$device adopt keys -owner o -managed fields -actor a -approval x
  ?-expected view?` records an ownership claim of each object in the journal. It does not
  write to the device. All claims are written, or none. An object that changed after the
  expected view gives `bigip.adopt.changed`, of the type `STALE`.
- **Claim.** A dictionary with `authority`, `key`, `owner`, `managed`, `revision` if the
  source gave one, `digest`, `actor`, `approval` and `at`, in seconds since 1970.
  `$device claims keys` gives the claim of each key, or an empty value.
- **Owner.** `$device transaction -owner o` changes objects for that owner. A claim of
  another owner is a preview blocker and a commit error: `bigip.ownership.other`, of the
  type `CONFLICT`. A transaction without an owner changes only objects that have no claim.
  `$device relinquish keys -owner o -actor a -approval x` ends the claims and leaves the
  objects in place. A key without a claim gives `bigip.ownership.none`.
- **Sources.** `sources` maps each field that another driver gave to that driver.
  `::bigip::source_of $observation name` gives the driver of a field.
- **Differences.** When two drivers give a field differently, the first driver in the
  order of the profile wins. The `differences` of an observation map each such field to a
  dictionary from the other driver to its value. Each item of the `differences` of the view
  has `key`, `field`, `source` (the driver of the kept value), `kept` if there is one, and
  `others`, a dictionary from each other driver to its value.
- **Values.** A path names a field, such as `{members /Common/web1:80 ratio}`. Text that is
  a decimal integer is an integer, and other text is text. `::bigip::value text 80` keeps
  the type text. `::bigip::value null` is a null for `converge`. `::bigip::pending source`
  is a value that another resource gives later: `qualify` refuses it.
- **Preview.** A dictionary with `digest`, `ready`, `changes`, `blockers`, `irreversible`,
  `in_place`, `groups` and `json`.
- **Irreversible.** Each step of `irreversible` has no inverse: a dictionary with `code`,
  `target` and `reason`.
- **`accept_irreversible`.** Accepts these steps. Without it, `submit` and `commit` refuse
  them: `bigip.qualify.irreversible`.
- **`forbid_irreversible`.** Refuses these steps, also after an accept:
  `bigip.call.irreversible`. On an outcome, the two calls apply to `revert`.
- **Groups.** Each ordered group is a dictionary with `driver` and `keys`. The list is
  empty when one driver carries the whole change as one switch.
- **`accept_ordered`.** Accepts an ordered plan: the change runs as the groups, each in
  its own native transaction. Without it, `submit`, `commit` and `prepare` refuse the plan:
  `bigip.plan.ordered`. On an outcome, it applies to `revert`.
- **`activation key mode`.** `copy` or `in-place` for a WAF policy or an access profile
  that traffic uses. With `in-place` the store and the apply run before the switch, and
  each owner of `in_place` is a dictionary with `target` and `reason`.
- **Status.** A dictionary with `id`, `state` and `attempts`.
- **Prepared.** `prepare` locks, runs each step before the switch, and stops before it.
  The prepared transaction renews the locks until `commit`, `stop`, its destructor or the
  hold limit, which `set_hold_limit` sets in seconds. Its run has the state `prepared`.
  `commit` sends the switch and gives the outcome. `stop` aborts before the switch, gives
  up the locks and gives the status. A second `commit` or `stop` gives
  `bigip.prepare.done`.

## Waits and callbacks

`load`, `adopt`, `relinquish`, `qualify`, `submit`, `commit`, `prepare`, the `commit` of a
prepared transaction, `outcome` and `revert` take
`-timeout ms`. 0 has no limit. The limit ends the wait, never the run. The error code is
then `bigip.wait.timeout`, the type is `CANCELLED`, and the fields have the run if it was
admitted. `$tx run` also gives it.

Each wait uses a call of the library, and `-timeout` is the limit of that call. The
library does the work on its own thread. A driver or a resolver in Tcl runs only on the thread of its
interpreter:

- During the wait of its command, the interpreter runs each callback.
- After the wait, such as when the limit ended it and the run continues, a callback runs
  in the event loop (`vwait`, `update`) or in the next wait of that thread.

`interp cancel` ends a wait, also from another thread. The error is then the error of the
cancel, and `$tx run` gives the run if it was admitted. Tcl also cancels a callback that
runs at that time, and the library gets no answer from it.

A callback cannot call the library while the library waits for it: the code is
`bigip.tcl.reentry`.

## Errors

`-errorcode` is `{BIGIP TYPE code fields}`. TYPE is the class in capitals, such as
`INVALID` or `STALE`, or `IN-DOUBT` or `PARTIAL`. `fields` is a dictionary with `class`,
`kind`, `code`, `retry`, `delivery`, `retryable`, `in_doubt` and `attempts`, and `run`,
`attempt`, `winner`, `operation`, `device`, `source`, `step`, `retry_after`, `status`, `errno`
and `cause` where they apply. `errno` is the POSIX name of the class, such as `ECONNREFUSED`. An
error in doubt and a partial error have no `errno`. `cause` has the fields and the message of the
error of the layer below. `trap` matches a prefix:

```tcl
try {
    $tx commit
} trap {BIGIP IN-DOUBT} {message options} {
    keep [dict get [lindex [dict get $options -errorcode] 3] run]
} trap {BIGIP STALE} {} {
    plan_again
}
```

`::bigip::retryable $options` gives the answer of the retry rule for a caught error.
`::bigip::raise $record` throws the error of a record, such as the record of another process.

## Tests

`::bigip::FixtureDevice new pool members` is a device in memory with one pool. Give it to a
profile as `{fixture $lab}` for iControl REST, or as `{tmsh $lab}` for tmsh. A driver in
Tcl can call `$lab answer $request` to give each request to the fixture.
`$lab add_portal /P/portal` adds an access profile with a policy,
so a change of its item `/P/portal_ent` with another change makes a switch. `$lab locks`
gives the number of lock and token data groups.
[bindings/tcl/tests/adaptor/test-adaptor.tcl](../../../tests/adaptor/test-adaptor.tcl)
runs the tests that show each call.

## Older names

`$adaptor write_secret` writes a warning and goes in the next minor version. Use
`$tx secret key path token`.
