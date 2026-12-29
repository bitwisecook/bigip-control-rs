# Front door: adaptor, device, view and transaction

[Adaptor and drivers](index.md) · [Tcl manual](../../index.md) · [TclOO reference](../../../bigip.man)

Open an adaptor, get the device of an authority, load objects into a view, and change them
through a transaction. The transaction gives a durable run and its outcome. The
[layers](../../../../../docs/design/layers.md#sync-and-async-calls) page gives the design.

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

## Objects and values

| Object | Methods |
|---|---|
| `::bigip::Connection https\|ssh\|shell_over_rest\|asm_shell\|file\|bytes\|fixture\|exchange ...` | `with_account account` |
| `::bigip::RestDriver new connection ?-tmui t? ?-name n?` | `route`, `sample_timing`, `sample_connections`, `declared_applications`, `declared_application`, `check_declared` |
| `::bigip::TmshDriver new connection ?-tmui t? ?-asm c? ?-shell c? ?-name n?` | `read`, `writer` |
| `::bigip::TmctlDriver new shell ?-name n?`, `::bigip::ArchiveDriver new connection ?-format f? ?-passphrase token? ?-name n?`, `::bigip::TmuiDriver new connection` | none |
| `::bigip::CachedDriver new driver -max_age seconds ?-max_bytes n?`, `::bigip::DriverList new driver ?driver ...?` | none. See [Use a cache and a list of drivers](#use-a-cache-and-a-list-of-drivers). |
| `::bigip::Adaptor open drivers ?-providers p?` | `device authority`, `run id`, `recover` |
| Device | `authority`, `ref class ?name?`, `load`, `names class ?-timeout ms?`, `caches`, `clear_caches`, `statistics view class ?-timeout ms?`, `transaction ?-request-id id? ?-owner owner?`, `restore stored`, `adopt keys`, `claims keys`, `relinquish keys` |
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
- **Drivers.** A dictionary from an authority to an `ArchiveDriver`, a live configuration driver,
  or a list of live drivers in order, such as `[list $tmsh $rest]`. A configuration read uses
  the next driver only when the one before it did not send. A write goes through the first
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
  ?-whole bool? ?-max_age seconds? ?-timeout ms?` gives a view. `-kinds` reads all the objects of the classes, and
  `-keys` reads the objects that you name. `-follow` also reads the objects at the end of the
  links, such as `{default_pool.monitor rules}`. With `-partial 1`, a kind that the device refuses
  does not stop the load: `$view refused` gives its error, and the use of that kind is an error.
- **Names.** `$device names ltm::Pool` gives the ref of each object of a class, without its
  settings.
- **Caches.** `$device caches` gives a dictionary for each cache in the driver, with `entries`,
  `bytes`, `hits`, `misses` and `writes`.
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

## Use a cache and a list of drivers

A cache and a list are drivers too, so they nest in any order:

| Tree | Use |
| --- | --- |
| `::bigip::DriverList new $rest $tmsh` | A read uses the first driver that answers. The next driver gives the fields that the first does not give, and answers if a request to the first was not sent. A write goes through the first driver that can carry it. |
| `::bigip::CachedDriver new $driver -max_age 300` | `$device load` and `$device names` can give an answer that the cache kept. |
| `::bigip::DriverList new [::bigip::CachedDriver new $rest -max_age 300] $tmsh` | Only the answers of iControl REST are kept. |
| `::bigip::CachedDriver new [::bigip::DriverList new $rest $tmsh] -max_age 300` | The joined answers are kept. |

This program puts a cache in front of a list:

<!-- example: source bindings/tcl/examples/adaptor/cached_drivers.tcl -->

- **A cache is your choice.** Without one, nothing is kept. You give the maximum age, and
  the memory if 64 MiB is not right. The data is in memory only, and secret values are not
  in it.
- **A write never uses a cache.** A transaction, its readback, an adoption and a recovery
  read from the device. Each write, file transfer and ConfigSync push of this adaptor
  empties the caches of all its devices. While a write runs or is in doubt, the caches of
  its device give nothing.
- **A cache does not see a change by another program,** such as the Configuration utility
  or a ConfigSync that starts on a peer. Give `load` a
  shorter `-max_age` in seconds, or 0 for an answer of the device. `$device clear_caches` empties
  the caches.
- **A view can have answers of different ages.** `$view read_at` gives the time of the oldest one.
- **An archive does not go into a cache.** The driver opens the file one time, so open a
  new adaptor for a file that changed.
- **All drivers of a list must reach one device.** The list compares the version, the build
  and the base MAC before it uses a second driver, and before each write. If they are
  different, the code is `bigip.device.identity-changed`. If the account of a driver cannot
  see the base MAC, that driver cannot write in a list. The code is
  `bigip.device.identity-unknown`.
- **Each driver has a name,** such as `rest` or `tmsh`, and the journal keeps the name for
  each change. Give a second driver of the same type a name with `-name`. A recovery uses
  the driver with that name. A cache and a list have no name.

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
