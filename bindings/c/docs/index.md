# BIG-IP C binding

[Getting started](getting-started.md) · [Read a snapshot](read-a-snapshot.md) · [Check a change](check-a-change.md) · [Errors and recovery](errors-and-recovery.md) · [Shared architecture](../../../docs/design/workspace.md)

[Read-only archive drivers](../../../reference/c/archive/index.html)

[Browse tmsh commands and topics](../../../reference/c/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../manual.dox)

The typed C API and the offline JSON protocol run in your process.
Use the C headers and link the native C SDK archive. From the source
checkout, set `BIGIP_SDK` to the extracted SDK directory. On Linux, run

```sh
cc -std=c11 -I"$BIGIP_SDK/include" bindings/c/examples/layers.c \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o layers-c
```

See [build and install](../../../docs/build-bindings.md#install-from-a-bundle)
for the native library and platform linker options. Free an owned JSON reply
with [`bigip_free`](bigip_free.md).

<a id="run-one-bridge-request"></a>

## Run one offline request

```c
#include "c/bigip.h"
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    // Run an offline request through the native library.
    char *response = NULL;
    if (bigip_invoke(NULL,
            "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}",
            &response) != BIGIP_OK) {
        fputs("BIG-IP protocol invocation failed\n", stderr);
        return EXIT_FAILURE;
    }
    // Show the reply. It is JSON, with a result or with an error.
    puts(response);
    bigip_free(response);
    return EXIT_SUCCESS;
}
```

Use a JSON library to read the result or the error. For C++17, see the [BIG-IP
C++ binding](../../cpp/docs/index.md).

## Headers for each layer

`c/bigip.h` includes all the headers of the typed API. Each layer has its own
header in the folder [bigip](../bigip): `model.h`, `secret.h`, `transport.h`,
`driver.h`, `control.h`, `as3.h`, `profile.h`, `application.h` and
`estate.h`. `call.h` has the types that all the layers use. The folder
`bigip/model` has one generated header for each module of the model. Include
one layer header if your program uses only that layer. The examples and the
tests are in folders with the same names as the layers.

## Check the version of the library

The headers and the library must come from the same release. Call
`bigip_abi_check(BIGIP_ABI_VERSION, &error)` first. If the library is older or
newer, the call fails with the code `bigip.abi.version`. C++, Go and Swift do
this check before the first connection. The other bindings do it when they load
their native module.

## Compose drivers for one authority

[Driver rules and cache limits](../../../docs/design/api/adaptor.md#driver-composition-diagram)
· [Driver declarations](../bigip/control.h)
· [Complete fixture](../tests/adaptor/adaptor_test.c)

<a id="c-driver-tree"></a>

<!-- diagram: linked driver-composition -->

![The adaptor receives one driver for an authority. An optional cache wraps the ordered children.](../../../docs/design/diagrams/driver-composition.svg)

The adaptor owns devices. Give its authority map one driver for each device.
The ordered driver selects the route. Add a cache if callers need to reuse a
recent observation. The children must address the same device.

<a id="c-compose-rest-and-tmsh"></a>

The example uses a REST driver and a tmsh driver that you already created. The
`check` helper reports and frees the error, then stops the example on failure.

```c
const bigip_driver *children[] = {rest, tmsh};
bigip_driver *ordered = NULL;
bigip_driver *cached = NULL;
bigip_error *error = NULL;
// Keep an object for one second, in one megabyte of memory.
bigip_cache_options cache = {.max_age_ms = 1000, .max_bytes = 1024 * 1024};

// Use REST first, and then tmsh. Put the cache in front of the two.
bigip_result result = bigip_driver_list(children, 2, BIGIP_LIST_ORDERED, &ordered, &error);
check(result, error);
result = bigip_driver_cached(ordered, &cache, &cached, &error);
check(result, error);
// Each new driver keeps the one below it, so you can release your handle.
bigip_driver_free(ordered);
result = bigip_drivers_add(drivers, "east-a", cached, &error);
check(result, error);
bigip_driver_free(cached);
```

Open the adaptor with that map and get its device. Use `bigip_device_load`
for a fresh view. Use `bigip_device_load_kept` with an age in milliseconds if
a recent observation is sufficient. The call checks both its age limit and
the driver's age limit. Transaction baselines, readback and recovery use
fresh evidence. Both load functions return before the caller can use the
view.

`bigip_estate_load` and `bigip_estate_load_kept` do the same for every device
of an estate. `bigip_device_names` reads the keys of a kind without the
settings, and `bigip_device_names_kept` accepts a kept answer.
`bigip_view_read_at` gives the time of the oldest answer in a view.

`bigip_device_caches` gives the entries, hits and misses of each cache. A cache
does not see a change by another program. Call `bigip_device_clear_caches`
after such a change. If an authority has two drivers of one type, give one of
them another name with `bigip_driver_set_name` before you make the list. A recovery needs the name that the run had.

## Open an adaptor and change a pool

[`control.h`](../bigip/control.h) is the front door. Make a connection to each
authority, a driver over each connection, and open an adaptor for the drivers.
Then get the device of an authority, load objects into a view, and change them
through a transaction. A transaction gives a durable run and its outcome.

```c
// Open the device: a connection, a driver for the connection, and an adaptor for the driver.
bigip_connection_exchange(rest_driver, &connection, &error);
bigip_driver_rest(connection, &driver, &error);
bigip_drivers *drivers = bigip_drivers_new();
bigip_drivers_add(drivers, "east-a", driver, &error);
bigip_adaptor_open(drivers, NULL, NULL, &adaptor, &error);
bigip_adaptor_device(adaptor, "east-a", &device, &error);
bigip_device_key(device, "ltm/pool", "/Common/checkout", &pool, &error);

// Draft a new ratio for one member of the pool. This step changes only the draft.
bigip_device_transaction(device, "change-42", &tx, &error);
const char *path[] = {"members", "/Common/web1:80", "ratio"};
bigip_data ratio = {.type = BIGIP_DATA_INTEGER, .integer = 5};
bigip_transaction_set(tx, pool, path, 3, &ratio, &error);

// Read the pool, and compare it with the draft. The preview shows each change.
bigip_transaction_load(tx, NULL, &error);
bigip_transaction_preview(tx, &preview, &error);

// Send the change, and wait for the result for a maximum of 30 seconds.
bigip_call *call = bigip_call_new(30000);
if (bigip_transaction_commit(tx, call, &outcome, &error) == BIGIP_FAILED) {
    fprintf(stderr, "%s: %s\n", bigip_error_code(error), bigip_error_message(error));
}
bigip_call_free(call);
```

- Each function that can fail returns `BIGIP_SUCCEEDED` or `BIGIP_FAILED`, and
  gives a `bigip_error` in its last parameter. `bigip_error_retryable` is the
  one retry question.
- Each function that does I/O takes a `bigip_call`, or NULL for no limit. A
  call has a limit in milliseconds from `bigip_call_new`, and another thread
  can end its waits with `bigip_call_cancel`. Either ends the wait, never the
  run: the class is `cancelled`, with the code `bigip.wait.timeout` or
  `bigip.wait.cancelled`. `bigip_transaction_run` then gives the run, and
  `bigip_run_outcome` waits again.
- A run can stay in doubt after a change of an iApp service or an iApps LX block
  whose answer was lost. It then holds the device. `bigip_run_review` reads what
  the device has, and `bigip_run_close` ends the run with the digest of that
  review, an actor and a reason. Neither changes the device.
- Free each handle with the function of its type. A text that a handle lends
  stays valid until you free that handle.
- A secret field takes a `bigip_secret_token`. The providers have the resolver,
  and only a driver that verifies the device gets the value.
- A connection holds no password. `bigip_connection_https` and
  `bigip_connection_ssh` ask the function of `bigip_providers_set_credentials`
  at each login, with the authority and the account. More than one
  `bigip_drivers_add` for one authority gives the drivers in that order.
- The certificate of a device must come from a public certificate authority.
  The `ca_file` or `ca_pem` of `bigip_tls_options` gives your own authorities,
  such as that of your company, as a PEM file or PEM text. Then only those are
  trusted. The first call fails with the code `bigip.transport.certificate` if
  the certificate is not from them, or does not have the name or the address
  that you connect to in its subject alternative name. The certificate that a
  new BIG-IP makes for itself normally does not have it, so give the device its
  own certificate first.

The [test](../tests/adaptor/adaptor_test.c) uses each function with the fixture
device.

## Read a database variable in its type

A database variable (`sys/db`) is text on the device. The device also gives the
range of the variable, and `bigip_view_variable` uses the range to give the
value its type:

```c
/* Get the variable from a view that has it. */
bigip_variable *variable = NULL;
bigip_view_variable(view, key, &variable, &error);
const bigip_variable_value *value = bigip_variable_get(variable);

/* Read only the member of the type. The text is there for each type. */
if (value->type == BIGIP_VARIABLE_FLAG) {
    printf("%s\n", value->flag ? "on" : "off");
} else if (value->type == BIGIP_VARIABLE_NUMBER) {
    printf("%" PRId64 "\n", value->number);
}

/* Free the variable. This also frees the value and the range. */
bigip_variable_free(variable);
```

`bigip_view_variable_default` gives the default of the device in the same way,
and `bigip_variable_permits` gives the range. A value that the range does not
permit has the type `BIGIP_VARIABLE_OUTSIDE`. An SCF has no ranges, so the call
fails with `bigip.view.not-provided`. The call also fails for the value of a
secret.

## Read local device readiness

`bigip_device_first_contact_password` drafts an expired management
password replacement from two versioned tokens. Use a durable journal and
accept the irreversible step before submitting. Readback tests the replacement
credential through the same verified connection. Recovery probes the credential
again without resending the change.

Call `bigip_device_first_contact` with a bootstrap password token to probe the
REST driver's configured account over a verified connection. The JSON gives
`active`, `expired`, or `unconfirmed`, and the HTTP status.

Call `bigip_device_baseline_readiness` to read the device's local MCP phase
and configuration, licensing and provisioning flags. The result uses JSON
null for unknown evidence. Free it with `bigip_text_free`.

Call `bigip_device_license_status` through a protected live REST or tmsh
carrier to read the licensed version, platform, end date and service-check
date reported by the running device. Missing fields are JSON null. Free the
result with `bigip_text_free`.

Call `bigip_device_workload_status` with a native workload document and its
placement to read the state of each object and entry that the workload writes.
The JSON gives `available`, `offline`, `absent` or `unknown`, next to the words
of the device. `no_status` tells why a state is unknown. The read changes no
run. Free the result with `bigip_text_free`.

Call `bigip_onboarding_extension_read` to read the installed Declarative
Onboarding (DO) extension and its schema range. Keep the result handle until
you finish reading its borrowed strings, then call `bigip_onboarding_extension_free`.
The original `bigip_device_onboarding_extension` returns the same report as JSON.

```c
bigip_onboarding_extension *extension = NULL;
bigip_error *error = NULL;
// Read the version of Declarative Onboarding on the device, and the schemas that it accepts.
if (bigip_onboarding_extension_read(device, NULL, &extension, &error) == BIGIP_SUCCEEDED) {
    printf("DO %s uses schemas %s to %s\n", bigip_onboarding_extension_version(extension),
           bigip_onboarding_extension_schema_minimum(extension),
           bigip_onboarding_extension_schema_current(extension));
    bigip_onboarding_extension_free(extension);
} else {
    fprintf(stderr, "%s\n", bigip_error_code(error));
    bigip_error_free(error);
}
```

`bigip_device_onboarding_preview` reads the scope of a proposed deployment.
It sends no device change. Its JSON has names and no declaration values:

| Member | Value |
|---|---|
| `requested` | The entries of the document. An entry has `class`, `name` and `properties`. The tenant itself has the class `Tenant`, and its name is null. |
| `previous` | The last document that DO deployed: `state` is `applied` with `entries`, `empty` or `unknown` |
| `observed` | What DO reads from the device: `state` is `inspected` with `entries`, or `refused` with `code` and `reasons` |
| `known_classes` | Each class of the document and of the last one |
| `possible_restores` | The entries and properties that only the last document has, or null if it is not known |
| `side_effects` | The changes outside the document. Each has `kind` and a sentence in `text`. |
| `side_effects_known` | False if `side_effects` has only the classes that the document names |
| `unknown_variables` | Database variables that the device does not have. A deployment refuses them. |
| `wrong_variables` | Each database variable whose value the device does not permit, with the reason. A deployment refuses them. |

The `kind` of a side effect gives its other members:

| `kind` | Members |
|---|---|
| `remove`, `may-remove`, `create` | `class` and `name` |
| `remove-communities`, `create-communities` | `count` |
| `other-communities` | `device` and `document`, two numbers of SNMP communities |
| `module` | `module`, `from` and `to` |

`bigip_device_onboarding_changes` reads the objects that a document names, and
gives each native field that the document sets. It changes nothing. DO also
changes objects that the document does not name, so read the preview too. This
JSON has values, but not one of a secret. Each item of `fields` has:

| Member | Value |
|---|---|
| `paths` | The JSON pointers of the properties that set the field. It is empty for an entry that only the device has. |
| `key` | The object, as `kind`, `name` and `parent`. Null if the document does not name it. |
| `field` | The name of the field, such as `mtu` |
| `effect` | `same`, `change`, `create`, `extra` (only the device has this entry), `secret` or `unclear` |
| `reason` | Only for `unclear`: `no_name`, `packed` (the device has the value inside another text), `not_read`, `no_type`, `form` or null |
| `now`, `after` | The value on the device and in the document, as `state` and `value`. Null if there is none. A `secret` does not have these members. |

`state` is `known`, `null`, `unset`, `unread` or `opaque`. An address and an
integer that a `double` cannot hold are texts. `unmapped` has the `class` and
the `path` of each property that the library knows no native field for.

`bigip_document_view` gives the same objects as a view, without a device, and
`bigip_view_document_object` finds the object of a block.

The DO preview can omit effects. Use `bigip_onboarding_task_read` to read one
existing task by UUID. Its state is running, succeeded, failed or unknown.
The result code comes from the task body and can be absent.
`bigip_onboarding_task_result_code` reports whether it wrote the code.
The message identifier is a borrowed string, or NULL when DO reports no
matching identifier. Call `bigip_onboarding_task_free` when you finish.
The original `bigip_device_onboarding_task` still returns JSON. Free JSON
results with `bigip_text_free`.

[Onboarding design](../../../docs/design/device-onboarding.md#configure-the-device-with-declarative-onboarding)
· [C fixture](../tests/adaptor/adaptor_test.c)

Call `bigip_device_network_settings` with `dns` or `ntp` to read the device's
management lists. `bigip_device_network_baseline` drafts their replacement from
settings JSON. Use `{"service":"dns","search":["example.net"]}` or
`{"service":"ntp","servers":["192.0.2.1"]}`. Omitted lists stay unmanaged and an
empty list clears the corresponding field.

Call `bigip_device_software_inventory` to read staged ISO images and boot volume
status through tmsh. `bigip_device_software_install` drafts an installation
from the staged filename, reviewed SHA-256 digest and inactive boot volume.
Review the effects before submission. A capability record and durable journal
are required to apply.

### Review an AS3 tenant

Use `bigip_device_as3_workload` to draft changes for one named AS3 tenant
from an ADC JSON declaration. This creates a transaction without device I/O.
AS3 owns the tenant's entire partition. Check the tenant name against the
reviewed declaration before drafting.

Run `bigip_transaction_compare` with a bounded call to fetch the baseline
and ask AS3 to compare the desired tenant. The operation requires a role
with write permission because AS3 can record comparison state. Review the
result with `bigip_transaction_preview`. Comparison leaves the transaction
unadmitted. Free the preview with `bigip_preview_free` and the draft with
`bigip_transaction_free` when you finish.

## Read device statistics

Call `bigip_device_statistics` with a loaded view of the same device and an
object kind. Free the JSON with `bigip_text_free`. Samples retain object
keys, including parent keys, native source and normalized values. A missing
device time or counter epoch is JSON null. Diagnostics carry unmatched rows
and refused fields. Add a `bigip_driver_tmctl` over a qualified shell
connection alongside the configuration driver to include it in route selection.

## Count scoped persistence records

Call `bigip_device_read_persistence_count` on a device with a protected tmsh
source. Set `by` to the client, node or pool-member selector and supply the
address in network order. For an exact pool member, supply the qualified
`pool` and nonzero `port`. A `bigip_persistence_count_info` view borrows the
member identity and gives the exact count and host read time. Release the
owning handle with `bigip_persistence_count_free`.

The `bigip_device_persistence_count` entry returns the same observation as JSON.
For a retiring member, pass a JSON scope such as

```json
{"by":"pool_member","pool":"/Tenant/web","address":{"ip":"192.0.2.10","route_domain":0},"port":443}
```

The JSON result contains the physical device and build, query, read start time
and record count. Free it with `bigip_text_free`. Only a successful result with
a zero count establishes an empty table for the requested scope.

[Persistence evidence](../../protocol/docs/connection-sample.md#count-scoped-persistence-records)

## Coordinate an estate stage

Open an estate with `bigip_estate_open` over an adaptor backed by
`bigip_providers_journal`. Supply serving paths if a DNS wide IP should move
traffic after all stage devices switch. Pass the release name, stage name,
ordered authorities and release policy to `bigip_estate_transaction`.
Build each participant's edits with the ordinary device draft API and copy
them into the stage with `bigip_estate_transaction_use_draft`.

Register a named rule with `bigip_estate_rule_new` and pass it to
`bigip_estate_open_with_rules`. Each rule reads a borrowed participant
preview before the coordinator starts preparing. A rule can refuse with a
public reason. Select caller-thread execution when the function depends on
that thread. A caller-thread call observes cancellation and its deadline
cooperatively when the callback returns. The estate and its stages retain
the rule context until the last reference is released.

Use `bigip_estate_transaction_preview` for the per-device previews and the
traffic guarantee. When the estate has serving paths,
`bigip_estate_transaction_cohorts` reports the live and idle cohorts.
Prepare the stage and then commit it or abort it with
`bigip_prepared_estate_stop`. `bigip_estate_transaction_commit` performs
prepare and commit in one call.

Keep the ID from `bigip_estate_transaction_id`. After an interrupted
coordinator, reopen the adaptor with the same journal and call
`bigip_estate_recover`. Use `bigip_estate_status` to inspect the decision,
epoch and phase of each participant. Commit results name the participant
runs in switch order. Free the JSON outputs with `bigip_text_free`.

Read these JSON outputs as structs with the parsers of
[`bigip/report.h`](../bigip/report.h). `bigip_stage_preview_read` gives the preview
of a stage with the full `bigip_preview` of each device. See
[Read a report as a struct](#read-a-report-as-a-struct).

A revert stops when another writer changed the device after the switch. The
stage then stays `decided` and keeps its devices reserved. Call
`bigip_estate_recover` once more, read each device and decide which value is
right. Then `bigip_estate_close` ends the stage as `partial`, with the name of
the person and the reason. It changes no value on a device. The status gives
the person, the reason and the time in `closed`. The call fails with
`bigip.lock.held` while a push of the stage has no known result, or a run of a
decided stage. A stage without a decision can end while a device does not
answer: `first_failure` then names that device, and each device that keeps a
change, with the objects.

## Read a report as a struct

Some functions give their report as JSON text. Each report has a parser in
[`bigip/report.h`](../bigip/report.h). The parser does no I/O, so it also reads a
text that the program stored:

| JSON from | Parser |
|---|---|
| `bigip_estate_status`, `bigip_estate_recover`, `bigip_estate_close`, `bigip_prepared_estate_stop` and the status of a scoped workload | `bigip_stages_parse` |
| Each function that commits a stage | `bigip_stage_outcomes_parse` |
| `bigip_estate_transaction_cohorts` | `bigip_stage_paths_parse` |
| `bigip_device_config_sync_group` | `bigip_config_sync_group_parse` |
| `bigip_estate_config_sync_preview` | `bigip_config_sync_preview_parse` |
| `bigip_estate_config_sync_apply` and `bigip_estate_config_sync_status` | `bigip_config_sync_record_parse` |
| `bigip_estate_transaction_sync_preview` | `bigip_config_sync_writers_parse` |
| `bigip_device_onboarding_preview` | `bigip_onboarding_preview_parse` |
| `bigip_device_onboarding_changes` | `bigip_onboarding_changes_parse` |
| `bigip_device_first_contact` | `bigip_first_contact_parse` |
| `bigip_device_baseline_readiness` | `bigip_baseline_readiness_parse` |
| `bigip_device_license_status` | `bigip_license_status_parse` |
| `bigip_device_network_settings` | `bigip_network_settings_parse` |
| `bigip_device_software_inventory` | `bigip_software_inventory_parse` |
| `bigip_run_review` | `bigip_run_evidence_parse` |
| `bigip_run_status_closed` | `bigip_run_closure_parse` |
| `bigip_outcome_audit` | `bigip_commit_audit_parse` |
| `bigip_device_workload_status` | `bigip_workload_status_parse` |
| `bigip_device_statistics` | `bigip_statistics_parse` |

```c
// Read the status of a stage, and print the phase of each device.
char *json = NULL;
bigip_stages *found = NULL;
if (bigip_estate_status(estate, id, call, &json, &error) == BIGIP_SUCCEEDED &&
    bigip_stages_parse(json, &found, &error) == BIGIP_SUCCEEDED) {
    const bigip_stage *stage = &found->stages[0];
    for (size_t i = 0; i < stage->participant_count; i++) {
        printf("%s: %s\n", stage->participants[i].name, stage->participants[i].phase);
    }
}
// The report lends each text until this call. It does not use the JSON any more.
bigip_stages_free(found);
bigip_text_free(json);
```

A text that is not the JSON of its report gives `bigip.c.argument`. A push of a
device group goes the other way: fill a `bigip_config_sync_intent`, and
`bigip_config_sync_intent_json` gives the JSON for
`bigip_estate_config_sync_preview`. `bigip_config_sync_target_json` does the same
for `bigip_estate_transaction_sync_group`, and `bigip_network_settings_json` for
`bigip_device_network_baseline`.

[C fixture](../tests/adaptor/adaptor_test.c)

## Adopt objects for an owner

`bigip_device_adopt` records an ownership claim of each object in the journal.
It does not write to the device. Give `expected` to adopt only objects that are
as that view read them.

```c
// Record that "shop" owns the members of the pool. This step does not write to the device.
const char *managed[] = {"members"};
bigip_adoption adoption = {.owner = "shop", .managed = managed, .managed_count = 1,
                           .actor = "ops", .approval = "CHG-1", .expected = review};
bigip_device_adopt(device, keys, 1, &adoption, &claims, &error);

// Tell the transaction who its owner is. It then can change the objects of "shop".
bigip_transaction_set_owner(tx, "shop", &error);
```

- A claim of another owner is a preview blocker and a commit error: class
  `conflict`, code `bigip.ownership.other`. A transaction without an owner
  changes only objects that have no claim.
- `bigip_device_claims` reads the claim of each key from the journal.
  `bigip_claims_at` gives NULL for a key without a claim.
- `bigip_device_relinquish` ends the claims and leaves the objects in place.
  Without a claim, the code is `bigip.ownership.none`.
- An object that changed after `expected` gives `bigip.adopt.changed`, class
  `stale`.

## Read and change typed objects

The folder [bigip/model](../bigip/model) has one generated header for each
module of the catalogue, such as `ltm.h`. Each kind of object has a struct, and
each field has a function with its own type. `catalogue.h` includes all the
headers, and [`kinds.h`](../bigip/model/kinds.h) has the rules. Each function is
`static inline` over `control.h`, so a header links nothing new.

This example goes from a virtual server to its certificate and its key. It
shows the serial number, and tells if the two match:

<!-- example: source bindings/c/examples/adaptor/certificate_path.c -->

### Find objects and read fields

| Call | Result |
| --- | --- |
| `bigip_ltm_pool_find(view, "/Common/web", &pool, &error)` | The object of a name |
| `bigip_ltm_pool_next(view, &cursor, &pool, &error)` | The next object of the kind |
| `bigip_ltm_pool_of(object, &pool)` | True if an object of any kind is a pool |
| `bigip_ltm_pool_get_description(pool, &text, &error)` | The value of a field |
| `bigip_ltm_pool_next_members(pool, &cursor, &member, &error)` | The next part or link of a field |

Each of these calls, except `_of`, gives a `bigip_got`:

| Value | Meaning |
| --- | --- |
| `BIGIP_GOT_VALUE` | The output has the value. |
| `BIGIP_GOT_EMPTY` | The device has no such object, the field is not set, or the list has no more items. |
| `BIGIP_GOT_WORD` | The field has a word in place of its usual value. The function with `_text` or `_name` gives it. |
| `BIGIP_GOT_FAILED` | The error tells why there is no value. |

A kind or a field that the load did not read is an error with the code
`bigip.view.not-loaded`, and never an empty list or an empty field. A cursor
starts at 0. You can continue a list after the error of one item.

- The view lends each text, address, network and list. They stay valid until you
  free the view.
- An address or an endpoint is a `bigip_endpoint`, and a network is a
  `bigip_network`. `bigip_network_contains` tells if an address is in a network.
  The `text` of a network is the text of the device, because BIG-IP takes
  `192.0.2.5` and `192.0.2.5/32` as different entries.
- The destination of a monitor, such as `*:80`, is a `bigip_probe_target`. Its `address` is
  NULL for the address of the member or the node that uses the monitor.
- A time is a `time_t`. `enabled` and `disabled` are a `bool`.
- A field with a fixed set of words gives an `enum`, and a `switch` takes it. A
  later version of BIG-IP can give a new word. The enum is then
  `..._UNRECOGNISED`, and the function with `_text` gives the word. `..._text()`
  and `..._from()` change an enum to a word and back.
- A field with a link has two functions. `..._get_cert()` gives the other object,
  or the reason why the view does not have it. `..._get_cert_name()` gives its
  full path, and works without the object.
- A field with more links has `..._get_profiles()`, which gives the names, and
  `..._next_profiles()`, which gives the objects. If the targets can have many
  kinds, `next` takes a kind, or NULL for all of them.
- `bigip_object_next_user` gives the objects with a link to an object, and
  `bigip_object_parent` gives the owner of a part. `pool.object` is the object
  of any kind behind `pool`.

### Change objects

```c
#include "c/bigip/model/ltm.h"

// Open a transaction. The next steps change only the draft, and not the device.
bigip_ltm_pool_edit edit;
check(bigip_device_transaction(device, "change-42", &tx, &error), &error);

// Get the edit of the pool. It is false if the object is not a pool.
if (!bigip_ltm_pool_edit_of(tx, bigip_object_ref(pool.object), &edit)) stop("not a pool");

// Set the description, and give the number of active members its default.
check(bigip_ltm_pool_set_description(edit, "checkout", &error), &error);
check(bigip_ltm_pool_clear_min_active_members(edit, &error), &error);

// Change one member. The other members stay as they are.
check(bigip_ltm_pool_member_set_ratio(bigip_ltm_pool_edit_members(edit, "/Common/web1:80"), 5, &error), &error);

// Send all the changes together. If the device refuses one, it changes nothing.
check(bigip_transaction_commit(tx, NULL, &outcome, &error), &error);
```

- An edit has a `set` and a `clear` function for each field that a program can
  change. A field that the device sets has none.
- `bigip_key_part` gives the key of a part, such as a member of a pool, for
  `bigip_transaction_add` and `bigip_transaction_delete`.
- `bigip_ltm_pool_edit_of` refuses a key of another kind.

The tests [kinds_test.c](../tests/model/kinds_test.c),
[links_test.c](../tests/model/links_test.c) and
[lists_test.c](../tests/model/lists_test.c) use these calls. After a change of
the catalogue, `bigip-control-generate c bindings/c/bigip/model` writes the
headers again.

## API reference

The static library parses BIG-IP addresses. See the [complete C
example](../../../c-family-api/c_endpoint_example.html).

- [bigip_status](bigip_status.md)
- [bigip_invoke](bigip_invoke.md)
- [bigip_free](bigip_free.md)

[Operations and error codes](../../protocol/docs/README.md)

## Read a topology snapshot

The static library opens an SCF, UCS or QKView file. The example follows the
full paths between LTM and BIG-IP DNS objects. The Doxygen manual contains the
program and its build commands.

[Read a topology snapshot](../../../c-family-api/c_archive_example.html)

## Decode a saved timing response

The static library decodes a saved stats reply of an iRule. Each unsigned
counter has a flag that shows if it is present. The Doxygen manual contains the
program and its build commands. See the [C timing
reference](../../../c-family-api/c_rule_timing_example.html).

## Sample timing from a connected rule

A REST driver reads the counters of each event. It reads the identity of the
device before and after the counters. If the identity changes, the sample fails.
See the [C sampling
reference](../../../c-family-api/c_sample_timing_example.html).

## Read a projected REST inventory

Pass a native REST driver to `bigip_driver_inventory_rest` with a concrete
catalogue kind, a partition, and a row budget. An empty field array requests
only identity and generation. For example, request the interval of HTTP
monitors in `Common`:

```c
const char *fields[] = {"interval"};
const bigip_rest_inventory_request request = {
    .authority = "edge", .kind = "ltm/monitor/http", .partition = "Common",
    .fields = fields, .field_count = 1, .page_size = 100, .max_rows = 1000,
};
bigip_rest_inventory *inventory = NULL;
if (bigip_driver_inventory_rest(driver, NULL, &request, NULL, &inventory, &error) == BIGIP_SUCCEEDED) {
    for (size_t i = 0; i < bigip_rest_inventory_count(inventory); ++i) {
        const bigip_observation *row = bigip_rest_inventory_at(inventory, i);
        const bigip_field *interval = bigip_observation_field(row, "interval");
        /* Check interval->state before reading its value. */
    }
    bigip_rest_inventory_free(inventory);
}
```

The inventory owns the rows it lends. It preserves the member, build and
per-object generations. Use the result for discovery. A missing selected
field remains unread, and a complete offset scan cannot prove device-wide
absence or one device-wide revision.

### Inspect related captures in one snapshot

After reading listeners with the `default-pool` field and pools with the
fields you need, pass both captures to `bigip_inventory_snapshot_new`.
Use `bigip_inventory_snapshot_view` for exact keyed lookups, and
`bigip_inventory_snapshot_link` to follow the listener's `default-pool`
field. A pool that was outside the capture reports
`BIGIP_INVENTORY_LINK_NOT_LOADED` with a null observation. Both lookups run
locally against the same captured view.

The snapshot owns its evidence and can outlive the input captures. The view and
observations borrow the snapshot. Release them by freeing the snapshot. The
captures may have completed at different times.

### Page through a snapshot

Use `bigip_inventory_snapshot_scan` with a concrete kind, optional partition,
and optional field projection. Each scan keeps the snapshot alive and can be
used after freeing the snapshot handle. Call `bigip_inventory_scan_page`
with a positive row limit and a null cursor for the first page.

Use `bigip_inventory_page_next` to borrow the continuation. Copy it with
`bigip_inventory_cursor_copy` before freeing the page if you need to keep
it, and release the copy with `bigip_inventory_cursor_free`. A continuation
belongs to one scan, even when two scans share a revision. A cancelled call
leaves the continuation usable. Each page owns its projected observations.

Page exhaustion and collection coverage are separate. Check
`bigip_inventory_scan_has_coverage` before interpreting a missing row as
absence. Projected REST snapshots give no such coverage.

### Refresh selected inventory collections

Pass a fixed array of distinct requests to `bigip_driver_inventory_set`. The
set retains the REST connection, member and running build. Use
`bigip_inventory_set_refresh` with the exact kinds and partitions affected by
an audit hint. The set publishes a new revision after all selected reads
succeed. A failed or cancelled refresh retains the previous revision.

Use `bigip_inventory_set_snapshot` for local scans and links, or
`bigip_inventory_set_projection` for one collection's rows and capture time.
Free each returned handle with its matching free function. Previously
returned snapshots and projections remain usable after refresh and after
`bigip_inventory_set_free`. A continuation still belongs to its original scan.

## Sample a connection table

A REST driver reads the connections to a listener port. The sample contains the
identity of the device, and the addresses and counters of the client leg and the
server leg. A route domain or port that the device did not report has a flag.

[C sampling reference](../../../c-family-api/c_sample_connections_example.html)

## Find workload associations

Use `bigip_estate_workload_associations` when you have a workload identity
or an estate object and want to discover the related objects or workloads.
Select `BIGIP_ASSOCIATION_BY_WORKLOAD` with the provider and workload name, or
`BIGIP_ASSOCIATION_BY_OBJECT` with the authority and a `bigip_key`. Use a
child key when the relationship is with a pool member or other part.

Supply a `bigip_association_resolver` from your inventory, names or registry.
It runs on the calling thread. Add one observation per source with
`bigip_association_answer_add`. The library copies the text and keys before the
callback returns. Use `bigip_association_answer_active` to check the call
budget and bound work inside the resolver. A failed callback returns a typed
`bigip_error` and gives no report.

Read the original selector with `bigip_association_report_lookup`. Iterate
sources with `bigip_association_report_source_at` and read each source's
rows with `bigip_association_report_association_at`. Each source has its own
revision and coverage. A partial source with no rows can have an unknown
revision. Each row has an optional ambiguity reason. The report owns the
borrowed strings and keys until `bigip_association_report_free`. These reads
give evidence for navigation and never grant write authority.

## Read RRD history

Use a connected REST driver with access to the device utility. The request names
one fixed dataset, a window of Unix seconds, and a requested resolution. Rows
cover the interval after the start through the end, inclusive of the end.

```c
// Ask for the number of connections, with one value for each minute.
const bigip_rrd_query query = {BIGIP_RRD_CONNECTIONS, start_unix, end_unix, 60};
bigip_rrd_sample *sample = NULL;
bigip_error *error = NULL;
if (bigip_driver_rrd_history(rest, NULL, &query, NULL, &sample, &error) == BIGIP_SUCCEEDED) {
    bigip_rrd_info info;
    if (bigip_rrd_sample_info(sample, &info)) {
        for (size_t i = 0; i < info.count; ++i) {
            bigip_rrd_row row;
            // A minute without a value is not a zero, so leave it out.
            if (bigip_rrd_sample_row(sample, i, &row) && row.values[0].present) {
                printf("%" PRIu64 ": %g\n", row.unix_seconds, row.values[0].value);
            }
        }
    }
}
bigip_rrd_sample_free(sample);
bigip_error_free(error);
```

Include `<inttypes.h>` for `PRIu64`. The two column names and the verified
member identity borrow the sample. Numeric rows are copied. The sample
records the observed cadence separately from the requested resolution.
Supply a `bigip_call` to bound or cancel the wait.

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Compile the example and
run it with the path of an application, such as `/Common/shop`.

`bigip_declared_plan_new` opens no connection. The properties of an object are JSON text.
Draft changes with `bigip_device_declared_workload` and a durable journal.
Load the baseline and review the preview before committing.
Draft retirement with `bigip_device_declared_retirement`, giving the full
application path and the explicit owner. Load the baseline, review the preview,
and call `bigip_transaction_accept_irreversible` before committing the deletion.

`bigip_declared_compare` compares a declaration with a saved response.
`bigip_declared_rehearse` runs a plan on a device in memory. The last output of a
function that can fail is a `bigip_declared_failure` with the cause.

[C declared application reference](../../../c-family-api/c_declared_example.html) · [Rules and limits](../../protocol/docs/declared.md)

## Deploy an AS3 tenant or an application of FAST

[`as3.h`](../bigip/as3.h) plans one tenant of an AS3 declaration as a
transaction. AS3 owns the full partition of the tenant, and deletes each object
that is there and not in the declaration. Call `bigip_transaction_compare`
before the preview: only a comparison on the device shows what AS3 changes.

```c
// Make a transaction for the tenant. This step does not use the device.
bigip_device_as3_workload(device, declaration, "Shop", "example-shop", NULL, &change, &error);

// Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
bigip_transaction_compare(change, NULL, &error);
bigip_transaction_tenant_reviews(change, &reviews, &error);
const bigip_tenant_review *review = bigip_tenant_reviews_at(reviews, 0);
for (size_t i = 0; i < review->change_count; ++i) {
    printf("%s %s\n", review->changes[i].effect, review->changes[i].path);
}
bigip_tenant_reviews_free(reviews);
```

For FAST, `bigip_device_fast_render` renders a template, and
`bigip_device_fast_workload` plans the application. AS3 deploys it with the
other applications of the tenant. The [example](../examples/adaptor/as3_tenant.c)
has all the steps. The [guide](../../../docs/guides/managed-appliance.md) has the
rules for secrets, a lost reply and an undo. A deployment needs a lab record for
the exact versions of AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

The headers below `bigip/document/` have the types and the functions of each engine: AS3, DO, FAST, iApps, iApps LX
and the Declarative API. Each block of a document has its own type, and each property has a function. No call here uses a
device.

```c
/* Read the declaration. The document lends every value and every path, so free it last. */
bigip_document *document = NULL;
bigip_error *error = NULL;
if (bigip_as3_parse(json, &document, &error) != BIGIP_SUCCEEDED) {
    /* Show the error, and free it with bigip_error_free. */
}

/* Find each HTTPS service, in all tenants and applications, and follow its link to a pool. */
bigip_as3_service_https service;
for (size_t at = 0; bigip_as3_service_https_next(document, &at, &service) == BIGIP_GOT_VALUE;) {
    bigip_as3_pool pool;
    if (bigip_as3_service_https_get_pool(service, &pool, &error) == BIGIP_GOT_VALUE) {
        printf("%s uses %s\n", bigip_document_object_path(service.object), bigip_document_object_path(pool.object));
    }
}
bigip_document_free(document);
```

- A getter gives `BIGIP_GOT_VALUE` for a value or its default, `BIGIP_GOT_EMPTY` for a property that is not there, and `BIGIP_GOT_FAILED` with an error for a value of a wrong type or a link to nothing.
- `bigip_document_finding_at` gives what does not follow the types of the engine.
- `bigip_document_find` gives the object of a link to the device, in a view that you loaded.

[Example](../examples/document/as3_service.c)

## Use secrets

Give the checked transaction's providers a resolver. Your draft carries a
`bigip_secret_token` until the executor needs the value for the protected write.
The example writes a password to a monitor and verifies encrypted readback.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_CA_FILE`,
`BIGIP_JOURNAL` and `SECRETS_DIRECTORY`. Compile the example with libcurl and
run `./write_secret "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/c/examples/secret/write_secret.c -->

A chain, an agent and the transaction's providers retain their resolvers. You
can free your pointer once one of them has accepted the resolver.

`bigip_secret_resolver_new` makes a resolver from a function and a context. The function
has three answers:

| Answer | Meaning |
| --- | --- |
| `true`, after `bigip_secret_answer_set` | The value. The library copies it. |
| `true`, without a value | The store does not have the secret. |
| `false` | The store cannot answer. |

This one reads Vault. `vault_read` and `vault_free` are functions of your program, for
example with libcurl:

```c
// Answers one question for a secret. The context has the connection to Vault.
static bool vault_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    char *value = NULL;
    int status = vault_read(context, lookup->location, lookup->version, &value);
    // Vault does not have the secret. The library then asks the next store.
    if (status == 404) return true;
    // The library copies the value, so the program can overwrite its own copy.
    bool stored = status == 200 && bigip_secret_answer_set(answer, value, strlen(value));
    vault_free(value);
    return stored;
}

// Make the resolver, and give it to the providers of the adaptor.
const bigip_secret_resolver *secrets = bigip_secret_resolver_new(vault_secret, vault, NULL, &error);
```

An agent that serves more than one application also has a map of names and
permissions. `bigip_secret_agent_new` takes a resolver for each kind of source in the map,
and `bigip_secret_agent_for_application` gives the resolver for a transaction. The next example
makes sure that an agent can supply the secrets of a plan. It shows the size of each
value, or the reason for a refusal.

Compile the example and run it with the path of a map and the path of a manifest.

<!-- example: source bindings/c/examples/secret/secrets.c -->

`bigip_secret_value_free` overwrites the value. A failure has a `bigip_secret_reason`. The
message does not have the error of your function, so keep that error in the context if you
need it.

[C write reference](../../../c-family-api/c_write_secret_example.html) · [C agent reference](../../../c-family-api/c_secrets_example.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Compile the example and run `./tmsh_change /Common/web "Web service"`.

<!-- example: source bindings/c/examples/driver/tmsh_change.c -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- `bigip_driver_tmsh_read` reads, and `bigip_driver_tmsh_run` sends one command.
- `bigip_driver_tmsh_transaction` sends commands together or not at all, and
  `bigip_driver_tmsh_merge` sends configuration text such as an iRule. To change part of an
  object, read its text with `without_defaults`, change the text and merge it.
- The arguments are a flat array. Put `BIGIP_TMSH_BEGIN` and `BIGIP_TMSH_END` around a list or
  a group of settings. `BIGIP_TMSH_SECRET` is the place for a secret, and only SSH accepts it.
- `bigip_error_delivery` tells how far a failed change came.

[C reference](../../../c-family-api/c_tmsh_change_example.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write a driver in C

To send iControl REST requests with your own HTTP client, write a function and give it
to `bigip_exchange_new`. The function gets a `bigip_rest_message`, and puts the
answer of the device in a `bigip_rest_answer`. The library makes the requests, checks
the answers and puts the value of each secret in the request.

| Answer | Meaning |
| --- | --- |
| `true`, after `bigip_rest_answer_set_status` | The device answered, with any status. |
| `false` | There is no answer, so the result is not known. |

The example uses libcurl. It reads a pool and writes a password to a monitor. Set
`BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `SHOP_CHECKOUT_PROBE`. Compile the
example with `-lcurl` and run `./driver /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/c/examples/transport/driver.c -->

`bigip_connection_exchange` makes a connection from the exchange, and `bigip_driver_rest`
makes a driver from the connection. They share the exchange, so you can free your pointer
immediately.

- Send each request one time, with a time limit, and do not follow a redirect.
- Do not log the body of a request, because it can contain a secret.
- The message does not have the error of your function, so keep that error in the
  context if you need it.

[C reference](../../../c-family-api/c_driver_example.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Compile the example and
run it with the full path of a pool. The fields of a member are valid until you
free the view. Examine the state of the `members` field, because a list that is not
loaded also has no members.

Use `--with-monitor` to show the monitor policy and the revision. One load reads them
with the members.

<!-- example: source bindings/c/examples/adaptor/pool_members.c -->

[C pool membership reference](../../../c-family-api/c_pool_members_example.html)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. The example reads the
interval, the timeout and the revision together. The two times are in seconds.
The REST and tmsh drivers read TCP monitors only.

```sh
./c_monitor_timing /Common/tcp-check
```

<!-- example: source bindings/c/examples/adaptor/monitor_timing.c -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Save the example below
in the SDK folder, then compile and run it:

```sh
cc -std=c11 -Iinclude virtual_configuration.c lib/libbigip-control.a -lpthread -ldl -lm -o c_virtual_configuration
./c_virtual_configuration /Common/frontend
```

The result contains the listener, the optional path of the pool and the paths of
the iRules, with one revision. If the driver does not establish all the fields,
the state is unknown.

To read through tmsh with the same HTTPS account, put `--tmsh` at the end.

<!-- example: source bindings/c/examples/adaptor/virtual_configuration.c -->

## Rehearse an estate transaction

![C rehearses LTM changes and compensation if DNS publication fails.](../examples/estate.svg)

[Build and run the complete
program](../../../c-family-api/c_estate_example.html) with the checkout estate
fixture. The program runs in memory and does not write to a device. Use
`--preview` to print the necessary actions and their prerequisites. A rehearsal
prints the blockers, the writes, the final observations and the objects that the
rollback did not put back.

<!-- example: source bindings/c/examples/estate/estate.c -->

## Plan a two-site canary

![C plans an east canary before promotion at both sites.](../examples/canary.svg)

[Build and run the complete
program](../../../c-family-api/c_rollout_example.html) with the checkout release
fixture. The planner returns the stages, the
object changes in dependency order and the traffic weights.

<!-- example: source bindings/c/examples/orchestrator/rollout.c -->

## Inspect a catalogue route

[Browse iControl REST routes and their
methods](../../../reference/c/rest/index.html) for the build instructions and
the command for each route. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.

```sh
./c_inspect_rest GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Put query parameters after `--`, as `NAME=VALUE` pairs. The program prints the
HTTP status, all the headers and the original bytes of the body.

<!-- example: source bindings/c/examples/driver/inspect_rest.c -->

## Read audit and LTM log evidence

Include [`bigip/logs.h`](../bigip/logs.h) and create a reader with
`bigip_log_reader_new`. Supply the authority, verified physical member and
software version, and whether the host opened the audit or LTM log. Feed
newline-framed bytes through `bigip_log_reader_push` in chunks of at most
16 KiB, with the host's receipt time in Unix milliseconds. The reader can
finish a record started in a previous call.

A returned batch belongs to the caller. Use `bigip_log_batch_count` and
`bigip_log_batch_at` to enumerate its evidence and
`bigip_log_batch_origin` to recover the provisioned scope. The strings remain
valid until `bigip_log_batch_free`. On transport loss, use
`bigip_log_reader_interrupted` to discard partial data and obtain a gap.
A gap calls for a fresh observation. Use the pool scope of a hint to choose
what to reread.

## Export original RRD files

Use `bigip_device_rrd_archive` with a `bigip_rrd_provider` and the expected
authority, appliance identity and boot. The origin callback supplies one
observation with `bigip_rrd_origin_set`. The copy callback appends chunks
with `bigip_rrd_transfer_write` and supplies one final receipt with
`bigip_rrd_transfer_finish`. The callbacks run on the calling thread.
The SDK copies strings and chunks within each callback.

For long copies, stop when the call is no longer active or when the writer
refuses a chunk. After success, `bigip_rrd_archive_bytes` and
`bigip_rrd_archive_receipt` lend views until `bigip_rrd_archive_free`.

A qualified provider must resolve the fixed dataset on the verified build,
open the canonical regular file without following a symlink, bound the read
and prove a consistent snapshot. The SDK checks identity, boot, byte count,
digest and header before exposing the image.

## Inspect configured TLS findings

Load `sys/file/ssl-cert`, both SSL profile kinds and any custom cipher groups
and rules the profiles depend on. These calls use the loaded view without
device requests. A certificate file can contain multiple entries. An SCF
can name a file while leaving its certificate details unread.

Call `bigip_view_certificate_findings()` and `bigip_view_ssl_profile_findings()`
from `bigip/tls.h`. Free each result with its matching free function. You can free
the view first. Row pointers are valid while the report is alive.

## Read configured certificate expiry

Load `sys/file/ssl-cert` into a device view, then call `bigip_view_certificate_expiry()`
from `bigip/tls.h`. The projection reads the view in memory. Call `bigip_certificate_expiry_free()` to release the inventory. Row pointers belong to the result.

The inventory carries the view authority, observation time if known, and
whether the read covered all certificate files. An empty complete inventory
means the view established absence. A limited or refused read retains its
coverage separately from each file’s expiry. A key, bundle detail, or TLS
handshake is outside this projection. The expiry describes the configured file.

## Read an exact TCP connection

Use `bigip_connection_read_tcp` with a native tmsh connection and a
`bigip_tcp_identity` holding the enrolled physical member, TMOS version
and build. Supply both literal client-side endpoints and both route domains.
A zero route domain is valid and must be marked present.

Use `BIGIP_TCP_SCOPE_EXACT` for a member-pinned read or
`BIGIP_TCP_SCOPE_OWNER` to check a reviewed floating group. Supply the
exact virtual and virtual-address paths with `BIGIP_TCP_SCOPE_LOCAL_LISTENER`
or `BIGIP_TCP_SCOPE_FLOATING_LISTENER` to validate the listener binding.
Floating modes require the full group path, local CM name and complete
peer set. Ownership modes require protected management replies.

`bigip_tcp_sample_get_summary` distinguishes absence, a unique row and an
ambiguous count. `bigip_tcp_sample_get_row` succeeds only for a unique row.
Each server-side endpoint is optional. Release the sample with
`bigip_tcp_sample_free` after reading its borrowed strings. The connection
can be freed before the sample. Pass a `bigip_call` for a deadline or
cancellation.

[Runnable C test](../tests/adaptor/tcp_sample_test.c) ·
[Listener binding contract](../../../docs/design/agent-sdk-acceptance.md#verify-the-exact-listener-binding)

## Verify a fleet TLS rollout

Use `bigip_tls_verify_rollout()` from `bigip/tls_rollout.h` with the approved
rollout, configuration inventory and independent TLS receipts. Use exact
physical member identities, qualified listener paths and SHA-256 digests.
Times are whole Unix seconds. For a default-profile test, omit the SNI and
still supply the name that the probe must verify.

The evaluation runs in memory. A successful call can return a held
rollout. Read `complete` from `bigip_tls_rollout_get_summary()` and inspect
the fleet holds and per-selection results for details. Inputs are borrowed
for the call. The report owns its data until `bigip_tls_rollout_free()`.

[Runnable C test](../tests/adaptor/tls_rollout_test.c) ·
[Fleet evidence contract](../../../docs/design/agent-sdk-acceptance.md#reconcile-the-fleet-tls-rollout)

## Probe an application over HTTP

Use `bigip_http_probe_observe()` from `c/bigip/http_probe.h` to collect
headers over a specific HTTP protocol from the current host. Supply an
operator-reviewed scope and vantage, a literal socket address with port,
and the application's authority. The authority supplies the name for TLS
verification. HTTP/1.x also accepts a separate Host override.

```c
#define SPAN(text) {(const uint8_t *)(text), sizeof(text) - 1}
// Send one request to this address, and make sure that the certificate has this name.
bigip_http_probe_request request = {
    .vantage = SPAN("support-eu1"),
    .scope_revision = SPAN("checkout-v2"),
    .endpoint = SPAN("192.0.2.10:443"),
    .authority = SPAN("checkout.example"),
    .resource = SPAN("/health"),
    .protocol = BIGIP_HTTP_PROBE_HTTP3,
    .method = BIGIP_HTTP_PROBE_HEAD,
    .trust = BIGIP_HTTP_PROBE_TLS,
    .timeout_ms = 2000,
};
bigip_http_probe_evidence *evidence = NULL;
bigip_error *error = NULL;
if (bigip_http_probe_observe(&request, &evidence, &error) == 0) {
    // The summary points into the evidence. Use it before you release the evidence.
    bigip_http_probe_summary summary;
    if (bigip_http_probe_get_summary(evidence, &summary)) {
        printf("HTTP status %u\n", (unsigned)summary.status);
    }
    bigip_http_probe_free(evidence);
} else {
    fprintf(stderr, "%s\n", bigip_error_message(error));
    bigip_error_free(error);
}
#undef SPAN
```

TLS uses public Web PKI roots unless you specify an exclusive PEM bundle.
Set `leaf_sha256` to require the exact reviewed leaf on the response socket.
The result owns its time, peer and allowable headers. Copy any borrowed spans
you need after freeing it. The call completes after response headers and
preserves HTTP error and redirect statuses. It makes a single request and an
HTTP/3 failure does not open a TCP connection.

## Attribute a live TLS socket to a native listener

Use `bigip_connection_observe_tls_listener` with a protected management
connection, the expected physical member and a local-only or floating
`bigip_tcp_scope`. Fill a `bigip_tls_listener_probe` with the literal endpoint,
verification name, SNI mode, explicit CA roots, route domain, and timeout in
milliseconds. The optional leaf pin is a 32-byte SHA-256 digest.

```c
bigip_tls_listener_sample *sample = NULL;
// Do a TLS handshake, and find the same connection on the device while it is open.
if (bigip_connection_observe_tls_listener(connection, providers, &member,
        &listener, &probe, call, &sample, &error) == BIGIP_SUCCEEDED) {
    bigip_tls_listener_summary summary;
    if (bigip_tls_listener_sample_get_summary(sample, &summary)) {
        print_evidence(&summary.tls.handshake, summary.tcp);
    }
    bigip_tls_listener_sample_free(sample);
}
```

The summary borrows the handshake, actual socket addresses and TCP sample
from the observation. Free the parent after using those views. The SDK
closes the socket before returning and withholds an observation if it cannot
establish one exact row within the budget.

## Probe a serving TLS listener

Call `bigip_tls_probe_handshake()` from `bigip/tls.h` with a literal socket
address, the DNS verification name, explicit PEM trust roots and a positive
timeout in milliseconds. Use `BIGIP_TLS_SNI_SEND` for the named path and
`BIGIP_TLS_SNI_OMIT` for a default path. Both verify the supplied DNS name.

Use `bigip_tls_handshake_get_summary()` to read the verified name, serving leaf
DER, connection start time and trust-root-set fingerprint. Copy any borrowed
data you will keep before calling `bigip_tls_handshake_free()`. Establish the
physical serving member separately before submitting a fleet rollout proof.

[Native C test](../tests/transport/tls_handshake_test.c) ·
[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Inspect a verified TLS connection

Call `bigip_tls_inspect_handshake()` when a serving observation must be
attributed while the connection remains open. The callback receives the
actual local and peer IP addresses and ports, the verified certificate
evidence, and a token for the current thread. The addresses do not include
BIG-IP route domains. Supply the reviewed domains when constructing a
`bigip_tcp_tuple` for a management-side exact read.

Call `bigip_tls_inspection_remaining_ms()` before a management read and cap
its call budget to the returned positive milliseconds. Use the inspection
read, write and flush functions to send and read approved application traffic
on the same TLS socket. Handle short counts. A failed write can have sent data.

The callback must return normally. Return false to withhold the result. A
trusted handshake whose inspection finishes late also gives no observation.
Once the callback returns, the native connection closes and its token cannot
be used. Copy evidence you need from the callback, or keep the owned handshake
result and free it with `bigip_tls_handshake_free()`.

[Native C inspection test](../tests/transport/tls_inspection_test.c) ·
[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Collect a fleet TLS receipt

Use `bigip_tls_serving_trust_revision()` when recording the approved PEM CA
roots. Call `bigip_tls_observe_serving()` with the reviewed rollout request,
path and enrolled listener address. In the synchronous callback, use the
socket tuple for independent member attribution and read the selector's
current revision. Pass those observations to
`bigip_tls_serving_set_attribution()` on the callback thread. Unknown
values can be NULL.

Use `bigip_tls_serving_receipt_get()` to fill separate
`bigip_tls_handshake_proof` and `bigip_tls_rollout_leaf` records. Keep the owned
receipt and both records live while passing the proof and separately read
configuration inventory to `bigip_tls_verify_rollout()`. Free the receipt
with `bigip_tls_serving_receipt_free()` when verification is done.

[Installed C fixture](../tests/transport/tls_serving_test.c) ·
[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Stream a verified encrypted UCS

Pass the acknowledged archive's basename, size and SHA-256 digest in a
`bigip_encrypted_ucs_request`. Its `device` field identifies the reviewed physical
member using the member ID, TMOS version and build. Use a staged `bigip_ucs_writer`
whose write callback consumes the entire borrowed span before returning. Both
callbacks run synchronously. The flush callback runs after verification.

```c
bigip_ucs_receipt *receipt = NULL;
bigip_result status = bigip_device_download_encrypted_ucs(
    device, &request, max_bytes, &staging, call, &receipt, &error);
if (status == BIGIP_SUCCEEDED) {
    bigip_ucs_receipt_info info;
    if (bigip_ucs_receipt_get_info(receipt, &info)) {
        /* Publish the staged output using the verified member, digest and size. */
    }
    bigip_ucs_receipt_free(receipt);
}
```

Dispose of private staging on failure. The [Adaptor transfer
contract](../../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs)
describes the verified REST route and transfer checks.
