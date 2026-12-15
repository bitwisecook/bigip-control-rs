# BIG-IP C++ binding

[Read-only archive drivers](../../../reference/cpp/archive/index.html)

[Browse tmsh commands and topics](../../../reference/cpp/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../manual.dox)

Build bigip.o with a C11 compiler as described in the [C manual](../../c/docs/index.md). Include cpp/bigip.hpp and link bigip.o into your POSIX C++17 application. Put bigip-control-bridge on PATH or supply its path as the second argument.

```cpp
#include "cpp/bigip.hpp"
#include <iostream>

int main() {
    const auto response = bigip::invoke(
        R"({"version":1,"operation":"monitor_policy","input":"/Common/tcp"})");
    std::cout << response << '\n';
}
```

bigip::invoke returns an owned std::string containing the JSON envelope. Use your JSON library to inspect the result or operation error. A transport failure throws std::runtime_error. An embedded NUL throws std::invalid_argument.

Run doxygen c/Doxyfile from the binding directory to generate this manual.

## API reference

Parse typed destinations from the static SDK. See the [complete C++ example](../../../c-family-api/cpp_endpoint_example.html).

- [bigip::invoke](invoke.md)

[Operations and error codes](../../protocol/docs/README.md)

## Read a topology snapshot

Use the static SDK to open an SCF, UCS or QKView and follow the qualified
references between LTM and BIG-IP DNS objects. The native manual includes a
complete C++ program with build commands.

[Read a topology snapshot](../../../c-family-api/cpp_archive_example.html)

## Decode a saved timing response

The C++ SDK returns owning event rows with `std::optional<std::uint64_t>`
counters. The native manual includes a complete program and build commands.
[C++ timing reference](../../../c-family-api/cpp_rule_timing_example.html)

## Sample timing from a connected rule

Use the read-only REST session to collect event counters and verify the
appliance identity before and after the read.
[C++ sampling reference](../../../c-family-api/cpp_sample_timing_example.html)

## Sample a connection table

Use the native REST read session with a listener port to read the verified
appliance identity and the client and origin legs. The sample preserves
binary addresses, optional route domains, ports and unsigned counters.

[C++ sampling reference](../../../c-family-api/cpp_sample_connections_example.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Compile and run the
example with a qualified pool path. The result owns its members and can
outlive the session. A member can have an unresolved address.

Pass `--with-monitor` to use `ReadSession::pool_configuration` and read the members,
monitor policy and revision together. If the pool changes during paging,
the configuration is unavailable.

<!-- example: source bindings/cpp/examples/pool_members.cpp -->

[C++ pool membership reference](../../../c-family-api/cpp_pool_members_example.html)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run the example
to read the configured interval, timeout and revision together. Both
durations are exact unsigned values in seconds.

```sh
./cpp_monitor_timing /Common/tcp-check
```

<!-- example: source bindings/cpp/examples/monitor_timing.cpp -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. From the extracted
SDK, save and run the complete example below.

```sh
c++ -std=c++17 -Iinclude virtual_configuration.cpp packages/libbigip_control_c.a -lpthread -ldl -lm -o cpp_virtual_configuration
./cpp_virtual_configuration /Common/frontend
```

The observation contains a typed listener, optional pool path and ordered
iRule paths at one revision. The REST driver requires all three fields.

Append `--tmsh` to read through tmsh over the same HTTPS connection.

<!-- example: source bindings/cpp/examples/virtual_configuration.cpp -->

## Rehearse an estate transaction

![C++ rehearses LTM changes and compensation if DNS publication fails.](../examples/estate.svg)

[Build and run the complete program](../../../c-family-api/cpp_estate_example.html)
with the checkout estate fixture. Pass `--preview` to print the proposed
actions and their prerequisites. A rehearsal prints preflight blockers,
write receipts, final observations and any compensation still pending.

<!-- example: source bindings/cpp/examples/estate.cpp -->

## Plan a two-site canary

![C++ plans an east canary before promotion at both sites.](../examples/canary.svg)

[Build and run the complete program](../../../c-family-api/cpp_rollout_example.html)
with the checkout release fixture. The planner runs in-process and returns
native stages, dependency-ordered object changes and traffic weights.

<!-- example: source bindings/cpp/examples/rollout.cpp -->

## Inspect a catalogue route

[Browse iControl REST routes and their methods](../../../reference/cpp/rest/index.html)
for build instructions and the exact command for each route. Set
`BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

```sh
./cpp_inspect_rest GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Append query arguments as `NAME=VALUE` pairs after `--`. The program
prints native HTTP status, repeated headers and exact response bytes.

<!-- example: source bindings/cpp/examples/inspect_rest.cpp -->
