# BIG-IP C binding

[Read-only archive drivers](../../../reference/c/archive/index.html)

[Browse tmsh commands and topics](../../../reference/c/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../manual.dox)

From the parent binding directory, build the POSIX transport with

```sh
cc -std=c11 -c c/bigip.c -o bigip.o
doxygen c/Doxyfile
```

Link `bigip.o` into your C application. Put bigip-control-bridge on PATH or pass its path explicitly. Release a successful response with bigip_free.

```c
#include "c/bigip.h"
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    char *response = NULL;
    if (bigip_invoke(NULL,
            "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}",
            &response) != BIGIP_OK) {
        fputs("BIG-IP bridge invocation failed\n", stderr);
        return EXIT_FAILURE;
    }
    puts(response);
    bigip_free(response);
    return EXIT_SUCCESS;
}
```

Use the application's JSON library to inspect the result or error. For C++17, see the [BIG-IP C++ binding](../../cpp/docs/index.md).

## API reference

Parse typed destinations from the static SDK. See the [complete C example](../../../c-family-api/c_endpoint_example.html).

- [bigip_status](bigip_status.md)
- [bigip_invoke](bigip_invoke.md)
- [bigip_free](bigip_free.md)

[Operations and error codes](../../protocol/docs/README.md)

## Read a topology snapshot

Use the static SDK to open an SCF, UCS or QKView and follow the qualified
references between LTM and BIG-IP DNS objects. The native manual includes a
complete C program with build commands.

[Read a topology snapshot](../../../c-family-api/c_archive_example.html)

## Decode a saved timing response

The static SDK returns unsigned rule timing counters with explicit presence
flags. The native manual includes a complete program and build commands.
[C timing reference](../../../c-family-api/c_rule_timing_example.html)

## Sample timing from a connected rule

Use the read-only REST session to collect event counters and verify the
appliance identity before and after the read.
[C sampling reference](../../../c-family-api/c_sample_timing_example.html)

## Sample a connection table

Use the native REST read session with a listener port to read the verified
appliance identity and the client and origin legs. The sample preserves
binary addresses, optional route domains, ports and unsigned counters.

[C sampling reference](../../../c-family-api/c_sample_connections_example.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Compile and run the
example with a qualified pool path. The borrowed member fields remain valid
until you free the result. Check the read state to distinguish a verified
empty pool from an unavailable member list.

Pass `--with-monitor` to use `bigip_session_pool_configuration` and read the members,
monitor policy and revision together. If the pool changes during paging,
the configuration is unavailable.

<!-- example: source bindings/c/examples/pool_members.c -->

[C pool membership reference](../../../c-family-api/c_pool_members_example.html)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run the example
to read the configured interval, timeout and revision together. Both
durations are exact unsigned values in seconds.

```sh
./c_monitor_timing /Common/tcp-check
```

<!-- example: source bindings/c/examples/monitor_timing.c -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the extracted
SDK, save and run the complete example below.

```sh
cc -std=c11 -Iinclude virtual_configuration.c packages/libbigip_control_c.a -lpthread -ldl -lm -o c_virtual_configuration
./c_virtual_configuration /Common/frontend
```

The observation contains a typed listener, optional pool path and ordered
iRule paths at one revision. The REST driver requires all three fields.

Append `--tmsh` to read through tmsh over the same HTTPS connection.

<!-- example: source bindings/c/examples/virtual_configuration.c -->

## Rehearse an estate transaction

![C rehearses LTM changes and compensation if DNS publication fails.](../examples/estate.svg)

[Build and run the complete program](../../../c-family-api/c_estate_example.html)
with the checkout estate fixture. Pass `--preview` to print the proposed
actions and their prerequisites. A rehearsal prints preflight blockers,
write receipts, final observations and any compensation still pending.

<!-- example: source bindings/c/examples/estate.c -->

## Plan a two-site canary

![C plans an east canary before promotion at both sites.](../examples/canary.svg)

[Build and run the complete program](../../../c-family-api/c_rollout_example.html)
with the checkout release fixture. The planner runs in-process and returns
native stages, dependency-ordered object changes and traffic weights.

<!-- example: source bindings/c/examples/rollout.c -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../../reference/c/rest/index.html)
for build instructions and the exact command for each route. Set
`BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

```sh
./c_inspect_rest GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Append query arguments as `NAME=VALUE` pairs after `--`. The program
prints native HTTP status, repeated headers and exact response bytes.

<!-- example: source bindings/c/examples/inspect_rest.c -->
