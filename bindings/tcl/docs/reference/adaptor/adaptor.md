# Front door: adaptor, device, view and transaction

[Adaptor and drivers](index.md) · [Tcl manual](../../index.md) · [TclOO reference](../../../bigip.man)

Open an adaptor with a driver for each authority. Use the device handle
to load a view or draft a checked change. A view keeps its
[observations](../../../../../docs/glossary.rst#term-Observation) from that load.
It can describe saved archive data or the values a connected driver returned.
Read a fresh view when you need newer evidence.

<a id="tcl-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An explicit load returns evidence that the view retains. A transaction uses baseline evidence to compute a separate preview.](../../../../../docs/guides/observation-flow.svg)

[Load and inspect an archive](archive.md) ·
[Call and wait design](../../../../../docs/design/layers.md#sync-and-async-calls) ·
[Recover an admitted run](../../errors.md#recover-after-a-lost-commit-reply)

This connected excerpt assumes access to the named authority and a provider
for its credentials. For an executable offline change, use the
[recovery fixture](../../errors.md#recover-after-a-lost-commit-reply).

```tcl
package require bigip::binding 2.0

proc password_of {authority account} {return $::env(BIGIP_PASSWORD)}

# Connect to the device with iControl REST. The library asks for the password when it logs in.
set https [::bigip::Connection https bigip.example:443 admin]
set driver [::bigip::RestDriver new $https]
set adaptor [::bigip::Adaptor open [dict create east-a $driver] \
    -providers [dict create credentials password_of]]
try {
    # Load the pool. This step reads the device.
    set device [$adaptor device east-a]
    set view [$device load -keys [list [$device ref ltm::Pool /Common/checkout]]]
    set pool [$view get ltm::Pool /Common/checkout]

    # Draft a change of one member. This step does not write to the device.
    set tx [$device transaction -request-id change-1]
    [[$tx edit $pool] part members /Common/web1:80] configure -ratio 5

    # Commit the change. The device gets all of the transaction, or none of it.
    set outcome [$tx commit]
    puts "run [[$outcome run] id]: committed [$outcome committed]"
} finally {
    $adaptor destroy
}
```

## Find workload associations

Use the connected estate to query a named workload or an authority-qualified
device object. The SDK passes the validated selector to your command prefix.
Keep each source's revision, attribution and coverage in its own dictionary.

```tcl
proc registry_evidence {source lookup} {
    # A registry client would query by lookup and report the revision it observed.
    return [list $source]
}
set estate [$adaptor estate]
set workload [dict create provider registry name checkout]
set object [dict create authority east-a key [[$adaptor device east-a] ref ltm::Pool /Tenant/checkout]]
set match [dict create workload $workload object $object]
set source [dict create source registry revision r7 associations [list $match]]
set result [$estate workload_associations [dict create workload $workload] \
    [list registry_evidence $source] -timeout 1000]
puts [dict get $result sources]
```

In the reverse direction, pass `[dict create object $object]` and return only
matches for that object. Part refs include their parent. Add `partial_reason`
for incomplete coverage and `ambiguity` for a candidate match. Return an empty
list when no source was observed. The prefix runs on the interpreter thread.
Bound any I/O in the prefix. The SDK checks the deadline before the callback
and rejects late results. The returned evidence grants no write authority.

## Objects and values

| Object | Methods |
|---|---|
| `::bigip::Connection https\|ssh\|tmsh_over_bash\|shell_over_rest\|asm_shell\|file\|bytes\|fixture\|exchange ...` | `with_account account` |
| `::bigip::RestDriver new connection ?-tmui t? ?-name n?` | `route`, `sample_timing`, `sample_connections`, `declared_applications`, `declared_application`, `check_declared` |
| [`::bigip::BashDriver new ssh`](ssh.md#select-tmsh-over-bash) | `capabilities ?-providers p? ?-timeout ms?` |
| `::bigip::TmshDriver new connection ?-tmui t? ?-asm c? ?-shell c? ?-name n?` | `read`, `writer` |
| `::bigip::TmctlDriver new shell ?-name n?`, `::bigip::ArchiveDriver new connection ?-format f? ?-passphrase token? ?-name n?`, `::bigip::TmuiDriver new connection` | none |
| `::bigip::RoutedDriver new primary ?-tmui t? ?-asm-shell c? ?-zonerunner-shell c?` | none |
| `::bigip::ListDriver new drivers ?-rule ordered?`, `::bigip::CachedDriver new driver maxAgeMs ?-max-bytes bytes?` | none |
| `::bigip::Adaptor open drivers ?-providers p?` | `device authority`, `estate`, `run id`, `recover` |
| Connected estate | `workload_associations lookup resolver ?-timeout ms?` |
| Device | `authority`, `ref class ?name?`, `load`, `load_kept maxAgeMs`, `names class ?-timeout ms?`, `names_kept class maxAgeMs ?-timeout ms?`, `caches`, `clear_caches`, `statistics view class ?-timeout ms?`, `transaction ?-request-id id? ?-owner owner?`, `restore stored`, `adopt keys`, `claims keys`, `relinquish keys` |
| View | `get class ?name?`, `find class ?name?`, `all class`, `objects`, `object ref`, `refused`, `differences`, `authority`, `read_at`, `to_dict` |
| Object | a method for each field, `ref`, `kind`, `name`, `parent`, `view`, `names field`, `links field ?class?`, `used_by ?class?`, `field_state field`, `to_dict` |
| Edit | `configure -field value ...`, `clear field ...`, `part field name`, `add field name ?-field value ...?`, `remove field name`, `fields`, `ref` |
| Transaction | `edit object`, `create class name ?-field value ...?`, `set`, `clear`, `pending`, `add`, `delete`, `activation`, `converge`, `secret`, `stored`, `load`, `preview`, `check`, `accept_irreversible`, `forbid_irreversible`, `accept_ordered`, `qualify`, `submit`, `commit`, `prepare`, `set_hold_limit seconds`, `run`, `request_id` |
| Prepared | `run`, `preview`, `commit ?-timeout ms?`, `stop` |
| Run | `id`, `status`, `outcome ?-timeout ms?`, `stop` |
| Outcome | `committed`, `attempt`, `run`, `accept_irreversible`, `forbid_irreversible`, `accept_ordered`, `revert ?-timeout ms?` |

- **Ownership.** An object owns the objects that it gives. Destroy an object to free its
  handle and the objects that it owns. When the interpreter is deleted, the handles that
  stay are freed.
- **Connection.** The transport to one authority. `https authority account
  ?-verify_tls bool? ?-ca_file path? ?-ca_pem text?`, `ssh authority account knownHosts`, `shell_over_rest https`,
  `asm_shell shell`, `file path`, `bytes name content`, `fixture device` (iControl REST and
  tmsh of the fixture) and `exchange exchange`. The exchange has the contract of
  [`Exchange`](../../index.md#write-an-exchange-in-tcl). A connection holds no password,
  and a driver keeps its own copy of it.
- **Drivers.** A dictionary from an authority to one driver. Use a
  [composition](#compose-drivers-and-permit-cached-reads) for a list or cache.
  Existing ordered lists remain valid. A configuration read uses the next
  driver only when the previous one did not send. A write goes through the first
  driver that carries the whole change. When no driver does, it runs as ordered groups.
  A live list may contain `RestDriver`, `TmshDriver` and `TmctlDriver`. An archive is read-only.
  Its `-format` is `scf`, `ucs` or `qkview`, and without it the driver infers the format. Its
  `-passphrase` is a `::bigip::SecretToken`, or the name of a secret, for an encrypted UCS.
  The `secrets` provider gives the value when the first read opens the file.
  A `TmuiDriver` is only the
  `-tmui` option of a REST or tmsh driver.
- **Raw methods.** The methods of a driver send one request without the adaptor, and take
  `-providers` and `-timeout ms`. They do not use the journal.
- **Providers.** A dictionary. `journal` is a folder for a durable journal. Without it,
  the journal is in memory. `secrets` is a resolver, as in
  [Use secrets](../../index.md#use-secrets). `credentials` is a command prefix that gets the
  authority and the account at each login, and returns the password or a `SecretValue`. An
  error of the command gives `bigip.credentials.failed`; a login without the command gives
  `bigip.credentials.none`.
- **Ref.** The list `{kind name}`, such as `{ltm/pool /Common/checkout}`. `$device ref` and the
  method `ref` of an object give it. `::bigip::part $pool ltm/pool/members /Common/web1:80` gives
  the ref of a part, for `$tx add` and `$tx delete`: the list `{kind name ref}` with the ref of its
  object. Each command that takes a ref also takes an object.
- **Load.** `$device load ?-kinds classes? ?-keys refs? ?-follow paths? ?-partial bool?
  ?-whole bool? ?-timeout ms?` gives a view of fresh observations. `-kinds` reads all the objects of the classes, and
  `-keys` reads the objects that you name. `-follow` also reads the objects at the end of the
  links, such as `{default_pool.monitor rules}`. With `-partial 1`, a kind that the device refuses
  does not stop the load: `$view refused` gives its error, and the use of that kind is an error.
- **View.** An object that owns the objects of one load. It does not read the device again.
  [Typed objects](../../index.md#read-and-change-typed-objects) shows how to use them. `to_dict`
  gives the whole view as a dictionary with `authority`, `objects` and `differences`. `objects`
  maps each ref to an observation: `key`, `source`, `presence`, `revision`, `fields`,
  `sources`, `differences` and `parts`. A field has its `state`, and a known field also has
  its `type` and its `value`. The method `to_dict` of an object gives its observation.
- **Adoption.** `$device adopt keys -owner o -managed fields -actor a -approval x
  ?-expected view?` records an ownership claim of each object in the journal. It does not
  write to the device. All claims are written, or none. An object that changed after the
  view of `-expected` gives `bigip.adopt.changed`, of the type `STALE`.
- **Claim.** A dictionary with `authority`, `key`, `owner`, `managed`, `revision` if the
  source gave one, `digest`, `actor`, `approval` and `at`, in seconds since 1970.
  `$device claims keys` gives the claim of each key, or an empty value.
- **Owner.** `$device transaction -owner o` changes objects for that owner. A claim of
  another owner is a preview blocker and a commit error: `bigip.ownership.other`, of the
  type `CONFLICT`. A transaction without an owner changes only objects that have no claim.
  `$device relinquish keys -owner o -actor a -approval x` ends the claims and leaves the
  objects in place. A key without a claim gives `bigip.ownership.none`.
- **Sources.** `sources` maps each field that another driver gave to that driver.
  `::bigip::source_of [$pool to_dict] name` gives the driver of a field.
- **Differences.** When two drivers give a field differently, the first driver in the
  order of the drivers wins. The `differences` of an observation map each such field to a
  dictionary from the other driver to its value. Each item of the `differences` of the view
  has `key`, `field`, `source` (the driver of the kept value), `kept` if there is one, and
  `others`, a dictionary from each other driver to its value.
- **Values.** A path names a field, such as `{members /Common/web1:80 ratio}`. Text that is
  a decimal integer is an integer, and other text is text. `::bigip::value text 80` keeps
  the type text. `::bigip::value null` is a null for `converge`. `::bigip::pending source`
  is a value that another resource gives later: `qualify` refuses it.
- **Preview.** A dictionary with `digest`, `ready`, `changes`, `blockers`, `irreversible`,
  `in_place`, `warnings`, `groups` and `json`.
- **Warnings.** Each of `warnings` says what the plan cannot check and the program should:
  a dictionary with `code`, `target` and `reason`. It blocks nothing.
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

## Compose a primary driver with operation routes

Use [`RoutedDriver`](../../../../../tcl-api/RoutedDriver.html#new) when one
configuration driver needs specialised routes.
Make a bare `RestDriver` or `TmshDriver`, then attach the applicable routes.

| Route | Carrier | Operation |
|---|---|---|
| `-tmui` | `TmuiDriver` over the primary HTTPS connection or the HTTPS origin of tmsh over REST | Configuration utility forms |
| `-asm-shell` | `Connection asm_shell` made from the primary tmsh connection | WAF policy operations over the shell |
| `-zonerunner-shell` | The primary tmsh connection with a shell | ZoneRunner commands |

Run [the complete example](../../../examples/adaptor/routed_driver.tcl) with
`tclsh bindings/tcl/examples/adaptor/routed_driver.tcl`. Use the native
`bigip::binding` package. The example prints `Registered east-a`. It does not need
credentials or a device.

<!-- example: source bindings/tcl/examples/adaptor/routed_driver.tcl -->

The primary and each route retain the same connection binding. For example, two
separately created HTTPS connections are different bindings even if their host
and account strings match. For SSH tmsh, use the primary SSH connection for
ZoneRunner or to make the ASM carrier. A separate HTTPS connection cannot
supply TMUI to that primary. The adaptor qualifies each operation before a
change. The routes do not open a general shell command interface.

The routed driver owns its inputs and works inside a list or cache. The older
leaf constructor options still work for existing callers.

## Compose drivers and permit cached reads

```tcl
set ordered [::bigip::ListDriver new [list $tmsh $rest] -rule ordered]
set cache [::bigip::CachedDriver new $ordered 300000 -max-bytes 67108864]
set adaptor [::bigip::Adaptor open [dict create east-a $cache]]
set device [$adaptor device east-a]
set view [$device load_kept 60000 -keys [list [$device ref ltm/pool /Common/checkout]]]
```

The list and cache retain their children. The adaptor retains the top-level
driver. Destroy the TclOO objects when their owners have copied the native
handles. This read permits observations up to 60 seconds old from a cache
configured for at most 5 minutes. Use `load` when you need fresh evidence.
Transaction baselines, qualification, readback and recovery all read fresh.

`names` reads the refs of a kind without the settings, and `names_kept` permits
a cache answer. The `read_at` method of a view gives the time of the oldest
answer in it, in milliseconds since 1970. `caches` gives a dictionary for each
cache, with `entries`, `bytes`, `hits`, `misses` and `writes`. Call
`clear_caches` after a change by another program.

If an authority has two drivers of one type, give one of them another `-name`.
A view gives the name as the source, and errors and the journal have it.
A recovery needs the name that the run had.

[Linked driver composition diagram](../../../../../docs/design/api/adaptor.md#driver-composition-diagram) ·
[Cache rules](../../../../../docs/design/api/adaptor.md#caches).

## Review an onboarding deployment

These reads of Declarative Onboarding change nothing, and their results have no secret value.
Each one takes `-timeout` and returns a dictionary.

- `$device onboarding_extension` has `version`, `schema_current` and `schema_minimum`. A device
  without the extension gives `BIGIP NOT-FOUND`.
- `$device onboarding_preview $document` has the scope of a deployment. `possible_restores` is
  not in the dictionary if the last declaration is not known.
- `$device onboarding_changes $document` has `now` and `after` for each native field that the
  declaration sets.
- `$device onboarding_task $id` has one observation of a task.
- `$device onboarding $reviewed $token` makes a draft of the deployment. It makes no request.

```tcl
# Show each entry that the deployment removes, makes or changes outside the declaration.
foreach effect [dict get [$device onboarding_preview $document] side_effects] {
    puts [dict get $effect text]
}
```

## Device statistics

`$device statistics $view ltm/virtual -timeout 10000` joins live statistics to a view loaded
from that device. It uses Tcllib's `json` package and returns a dictionary with `authority`,
`samples`, `unjoined` rows and `refused` fields. Each sample has the full object key, source,
and exact values by statistic ID. An unknown `time_unix_ns` or `epoch` is `null`.

Use `::bigip::TmctlDriver new $shell` alongside a REST or tmsh configuration driver to put
tmctl in the statistics driver order.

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

`::bigip::FixtureDevice new pool members` is a device in memory with one pool.
`::bigip::Connection fixture $lab` gives its iControl REST to a `RestDriver` and its tmsh to a
`TmshDriver`. The command of an exchange in Tcl can call `$lab answer $request` to give each
request to the fixture.
`$lab add_portal /P/portal` adds an access profile with a policy,
so a change of its item `/P/portal_ent` with another change makes a switch. `$lab locks`
gives the number of lock and token data groups.
[bindings/tcl/tests/adaptor/test-adaptor.tcl](../../../tests/adaptor/test-adaptor.tcl)
runs the tests that show each call.

## Inspect configured TLS findings

Load the certificate files, SSL profiles and cipher settings into one view.
Include the parent profiles and any custom cipher groups and rules.

```tcl
# Load the certificates, the SSL profiles and the cipher objects one time.
set view [$device load -kinds {
    sys/file/ssl-cert ltm/profile/client-ssl ltm/profile/server-ssl ltm/cipher/group ltm/cipher/rule
} -whole 1 -partial 1]
# Get the facts from the view. This does not read the device.
set certificates [$view certificate_findings]
set profiles [$view ssl_profile_findings]
# Show the file, the position in the file, and the time at which the certificate expires.
foreach row [dict get $certificates certificates] {
    puts [list [dict get $row path] [dict get $row position] [dict get $row expires seconds]]
}
# Show each file that the library could not read, with the reason.
foreach file [dict get $certificates unread] {
    puts stderr [list [dict get $file path] [dict get $file reason]]
}
```

Bundle positions start at one. Each expiry keeps signed Unix `seconds`
and `nanoseconds`. Unresolved profile settings omit `cipher_kind`,
`ciphers` or `post_quantum_groups` as applicable. A present empty list
means the profile has no active post-quantum group. The result dictionaries
survive the view. Check view coverage and use a serving handshake to identify
the certificate a listener presents.

## Read configured certificate expiry

Load the certificate-file kind into a view, then read the expiry inventory
without making another device request.

```tcl
set view [$device load -kinds sys/file/ssl-cert -whole 1 -partial 1]
set inventory [$view certificate_expiry_inventory]
foreach file [dict get $inventory files] {
    if {[dict get $file state] eq "expires"} {
        puts [dict get $file expires seconds]
    }
}
```

Check `complete` before treating an empty inventory as absence. A refused kind
can be retained in a partial load and is recorded separately from per-file
expiry. Times use signed Unix seconds and a nanosecond offset. The returned
dictionary and file refs can outlive the view.

## Collect a fleet TLS receipt

Use the literal listener socket, an enrolled rollout path and PEM trust roots.
The rollout's reviewed path determines the verified name and SNI. Compute the
trust revision with `::bigip::Adaptor tls_serving_trust_revision $ca_pem` when
reviewing the request.

```tcl
proc serving_attribution {socket evidence} {
    set budget [$socket remaining]
    return [read_serving_attribution [dict get $evidence local] [dict get $evidence peer] $budget]
}
set proof [::bigip::Adaptor observe_tls_serving $request $path 192.0.2.10:443 serving_attribution \
    -ca_pem $ca_pem -timeout 3000]
```

The command prefix receives a temporary socket command and evidence about the
same verified connection. Independently read the actual serving member and
selector, and return a dictionary with `member` and `selector_digest` when
known. The owned receipt uses integer Unix seconds and can be passed directly
to `verify_tls_rollout`. The socket closes before the adaptor returns.

## Verify a fleet TLS rollout

Use `::bigip::Adaptor verify_tls_rollout` with the approved request, observed
configuration inventory and independent handshake receipts. The command
makes no device requests. All timestamps are unsigned whole Unix seconds.

```tcl
set report [::bigip::Adaptor verify_tls_rollout $request $inventory $proofs [clock seconds]]
foreach result [dict get $report selections] {
    if {[dict get $result status] ne "verified"} {
        puts [list [dict get $result path] [dict get $result status]]
    }
}
```

| Dictionary | Fields |
|---|---|
| Request | `generation`, `scope_revision`, `expected_leaf`, `evidence_not_before`, `leaf_expires_at`, `max_evidence_age`, `required` |
| Required path | `path`, `selector_digest`, `verification_name`, `trust_revision` |
| Inventory | `scope_revision`, `complete`, `selections` |
| Configured selection | `path`, `observed_at`, and, when known, `selector_digest` and `leaf` |
| Handshake | `generation`, `scope_revision`, `path`, `observed_at`, `fresh_handshake`, `chain_verified`, and, when known, `serving_member`, `leaf`, `selector_digest`, `trust_revision` and `verified_name` |

A `leaf` has the hexadecimal `serial` and `sha256` digest. Scope, selector and
trust revisions are SHA-256 hexadecimal digests. A `path` has the physical
`member`, qualified `listener` and `selector` (`sni`, `default-profile`, `irule`
or `ltm-policy`). Supply a qualified `selector_object` for an iRule or LTM
policy. Omit `server_name` when exercising the default profile without SNI,
and still provide its reviewed `verification_name`.

The report contains `generation`, `reviewed_scope_revision`,
`observed_scope_revision`, `evaluated_at`, `complete`, `scope_holds` and
`selections` in approved path order. A matching configured leaf can still
produce `wrong-served-leaf` when the listener serves a fallback.
Check `complete` before completing the rollout.

## Stream a verified encrypted UCS

Pass a request dictionary containing the reviewed physical `member`, TMOS
`version` and `build`, and the acknowledged archive's `name`, `size` and
`sha256`. Use a private blocking writable channel with binary translation.

```tcl
fconfigure $stage -translation binary
set receipt [$device download_encrypted_ucs $request $stage $archiveBudget -timeout 60000]
close $stage
```

Publish staging once the call returns a verified receipt and the channel
closes successfully. Discard staging on failure or cancellation. Use the
[Adaptor transfer contract](../../../../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs)
for the REST carrier and transfer checks.
