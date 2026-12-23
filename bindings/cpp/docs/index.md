# BIG-IP C++ binding

[Read-only archive drivers](../../../reference/cpp/archive/index.html)

[Browse tmsh commands and topics](../../../reference/cpp/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../manual.dox)

The C++ binding has two parts. The typed API reads configuration and devices in
your process through the static C library. `bigip::invoke` sends requests of the
binding protocol to the bigip-control-bridge program.

Build bigip.o with a C11 compiler, as the [C manual](../../c/docs/index.md)
shows. Include cpp/bigip.hpp and link bigip.o into your POSIX C++17 application.
Put bigip-control-bridge on PATH, or give its path as the second argument.

cpp/bigip.hpp includes all the headers of the typed API. Each layer has its own
header in the folder [bigip](../bigip), with the same names as the
[C headers](../../c/docs/index.md#headers-for-each-layer). Each C++ header
includes the C header of its layer. The examples and the tests are in folders
with the same names as the layers.

```cpp
#include "cpp/bigip.hpp"
#include <iostream>

int main() {
    const auto response = bigip::invoke(
        R"({"version":1,"operation":"monitor_policy","input":"/Common/tcp"})");
    std::cout << response << '\n';
}
```

bigip::invoke returns the JSON reply as a std::string. Use a JSON library to
read the result or the error. If the process fails, the function throws
std::runtime_error. If the request contains a NUL byte, it throws
std::invalid_argument.

Run doxygen c/Doxyfile from the binding folder to make the Doxygen manual.

## Open an adaptor and change a pool

[`control.hpp`](../bigip/control.hpp) is the front door. Make a connection to
each authority, a driver over each connection, and open an adaptor for the
drivers. Then get the device of an authority, load objects into a view, and
change them through a transaction. A transaction gives a durable run and its
outcome.

```cpp
const auto connection = bigip::transport::Connection::exchange(std::make_shared<CurlDriver>());
bigip::Drivers drivers;
drivers.add("east-a", bigip::Driver::rest(connection));
const auto adaptor = bigip::Adaptor::open(drivers);
const auto device = adaptor.device("east-a");
const auto pool = device.key("ltm/pool", "/Common/checkout");

auto tx = device.transaction("change-42");
tx.set(pool, {"members", "/Common/web1:80", "ratio"}, 5);
tx.load();
const auto preview = tx.preview();
bigip::Call call(std::chrono::seconds(30)); // another thread can call.cancel()
try {
    const auto outcome = tx.commit(call);
    std::cout << "committed: " << outcome.committed() << '\n';
} catch (const bigip::cancelled_error &e) {
    if (e.run_id()) keep(*e.run_id()); // the run continues: adaptor.run(id).outcome() later
} catch (const bigip::error &e) {
    std::cerr << e.code_text() << ": " << e.message() << '\n';
}
```

- Each handle owns its object of the library. You can move it but not copy it.
  A `std::string_view` from a handle stays valid until you destroy that handle.
- A field value is a `bigip::Value`, which holds a `std::variant`. `5` is an
  integer and `"x"` is text.
- Each failure throws. Each exception derives from `bigip::error` and from one
  standard type, such as `bigip::not_found_error` from `std::out_of_range`.
  `error::retryable()` is the one retry question.
- Each function that does I/O takes a `bigip::Call`. With no call, the work
  runs on your thread and has no limit. A call has an optional limit, which
  counts from its creation, and another thread can end its waits with
  `Call::cancel()`. A call is move-only. Destroy it only after its waits return.
- A cancel or the limit ends the wait, never the run. The wait throws
  `bigip::cancelled_error`, never `bigip::deadline_error`. The code is
  `bigip.wait.cancelled`, or `bigip.wait.timeout` for the limit, which throws
  `bigip::timeout_error`, a `cancelled_error` whose `code()` is
  `std::errc::timed_out`. After the admission, `run_id()` has the run,
  `Transaction::run()` gives it, and `Run::outcome()` waits again. Before the
  admission, the request ends: there is no run, and nothing is sent.
- `bigip::transport::Connection` holds no password. `https()` and `ssh()` ask
  the function of `Providers::credentials` at each login, with the authority
  and the account.
- The certificate of a device must come from a public certificate authority.
  Give `https()` a `CaCertificates::file` or `CaCertificates::pem` with your
  own authorities, such as that of your company. Then only those are trusted.
  The first call fails with the code `bigip.transport.certificate` if the
  certificate is not from them, or does not have the name or the address that
  you connect to in its subject alternative name. The certificate that a new
  BIG-IP makes for itself normally does not have it, so give the device its own
  certificate first.
- A driver is a subclass of `bigip::Exchange` or a function. A resolver goes
  to `Providers::secrets`. If your function throws, the library gets no answer,
  and the exception does not go into the C library. A wait with no call nests
  the exception in its error.
- A secret field takes a `bigip::SecretToken`. Only a driver that verifies the
  device gets the value.
- `Preview::irreversible()` gives each step that has no inverse, as a
  `bigip::error`. `commit()` throws `bigip.qualify.irreversible` until
  `Transaction::accept_irreversible()`. `forbid_irreversible()` refuses them
  always. `Outcome` has the same two for a revert.
- `Transaction::activation(key, "in-place")` changes a WAF policy or an access
  profile that traffic uses before the switch, with no copy, and
  `Preview::in_place()` lists it. `"copy"` stages a copy and switches to it.
  Another mode throws `invalid_error`.
- `Preview::warnings()` gives what the plan cannot check and the program should,
  as a `bigip::error`. A warning blocks nothing.
- `Drivers::add("east-a", {Driver::rest(https), Driver::tmsh(ssh)})` reaches
  one device through more than one driver, in this order. A read uses
  the next driver only when the driver before it did not send. A write goes
  through the first driver that carries the whole change, as one switch.
  When no driver carries it, it runs as ordered groups, each in its own native
  transaction. `Preview::groups()` lists them: empty for one switch. `commit()`
  throws `bigip.plan.ordered` until `Transaction::accept_ordered()`. `Outcome`
  has the same for a revert. `Driver::tmsh(Connection::fixture(device))` gives
  tmsh of the fixture device, for tests.
- `device.statistics(view, "ltm/virtual")` reads statistics against an existing view of that device.
  It returns JSON with the full object key, exact numeric values, and diagnostics for unmatched
  rows and rejected fields. Use an integer-capable JSON parser to preserve large counters.
  Add `Driver::tmctl(shell)` alongside a REST or tmsh configuration driver to select tmctl in
  statistics driver order. Time and counter epoch are `null` until the source can prove them.
- When two drivers give a field differently, the first driver in the order of
  the drivers wins. `Observation::source_of(name)` and `sources()` give the
  driver of a field. `Observation::differences()` and `View::differences()`
  give the values of the other drivers.
- `Device::adopt(keys, adoption)` records an ownership claim of each object in
  the journal, with no write to the device. `Adoption` has the owner, the
  managed fields, the actor, the approval and an optional expected view. An
  object that changed after that view throws `stale_error`
  (`bigip.adopt.changed`).
- `device.transaction(id, "shop")` or `Transaction::set_owner("shop")` changes
  objects for an owner. A claim of another owner is a preview blocker, and
  `commit()` throws `conflict_error` (`bigip.ownership.other`). A transaction
  without an owner changes only objects that have no claim.
- `Device::claims(keys)` gives a `std::optional<Claim>` for each key, from the
  journal. `Device::relinquish(keys, owner, actor, approval)` ends the claims
  and leaves the objects in place.

The [test](../tests/adaptor/adaptor_test.cpp) uses each call with the fixture
device.

## Read and change typed objects

The folder [bigip/model](../bigip/model) has one generated header for each
module of the catalogue, such as `ltm.hpp` with the namespace
`bigip::model::ltm`. `catalogue.hpp` includes them all, and
[`kinds.hpp`](../bigip/model/kinds.hpp) has the rules.

```cpp
#include "cpp/bigip/model/ltm.hpp"

namespace ltm = bigip::model::ltm;
const auto key = device.key(ltm::Pool::kind, "/Common/checkout");
const auto view = device.load(key);
const ltm::Pool pool(view.at(key));
if (const auto mode = pool.load_balancing_mode()) std::cout << *mode << '\n';
for (const auto &[name, member] : pool.members()) {
    std::cout << name << ' ' << member.ratio().value_or(1) << '\n';
}

auto tx = device.transaction();
ltm::PoolEdit edit(tx, key);
edit.description("checkout");
edit.members()["/Common/web1:80"].ratio(5);
edit.clear_description();
```

- `key.part("ltm/pool/members", "/Common/web1:80")` gives the key of a part, for
  `tx.add` and `tx.remove`.
- A constructor throws `bigip::invalid_error` for an observation or a key of
  another kind.
- A field gives a `std::optional`, which is empty when the field is not set or
  is null. A field that the load did not read throws `bigip::not_loaded_error`,
  with the code `bigip.view.not-loaded`. An absent value never looks empty.
- A link is its name, and an address or an endpoint is a `bigip::AddressText`
  or a `bigip::EndpointText`: `bigip::parse_endpoint` gives its parts. A field
  of parts gives a `std::map` from each name to the class of the part.
- An edit has a function for each field that a program can change, and a
  `clear_` function. A field that the device sets has neither.
- An object is a view into its `View`, and an edit borrows its `Transaction`
  and its key.

The [test](../tests/model/kinds_test.cpp) uses the pool and its members with
the fixture device. After a change of the catalogue, `bigip-control-generate
cpp bindings/cpp/bigip/model` writes the headers again.

## API reference

The typed API parses BIG-IP addresses. See the [complete C++
example](../../../c-family-api/cpp_endpoint_example.html).

- [bigip::invoke](invoke.md)

[Operations and error codes](../../protocol/docs/README.md)

## Read a topology snapshot

`bigip::Driver::archive` opens an SCF, UCS or QKView file. The example follows the full
paths between LTM and BIG-IP DNS objects. The Doxygen manual contains the
program and its build commands.

[Read a topology snapshot](../../../c-family-api/cpp_archive_example.html)

## Decode a saved timing response

The API decodes a saved stats reply of an iRule. Each counter is a
`std::optional<std::uint64_t>`, because the device can omit it. The Doxygen
manual contains the program and its build commands. See the [C++ timing
reference](../../../c-family-api/cpp_rule_timing_example.html).

## Sample timing from a connected rule

A REST driver reads the counters of each event. It reads the identity of the
device before and after the counters. If the identity changes, the sample fails.
See the [C++ sampling
reference](../../../c-family-api/cpp_sample_timing_example.html).

## Sample a connection table

A REST driver reads the connections to a listener port. The sample contains the
identity of the device, and the addresses and counters of the client leg and the
server leg. A route domain or port that the device did not report is empty.

[C++ sampling reference](../../../c-family-api/cpp_sample_connections_example.html)

## Plan a declared application

The Declarative API of BIG-IP 21.1 holds all the objects of one application in one
declaration. The example compares two declarations. Then it reads the
applications on the device, and shows what prevents the plan.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Compile the example and
run it with the path of an application, such as `/Common/shop`.

A `bigip::DeclaredPlan` opens no connection. The properties of an object are JSON text.
Draft changes with `Device::declared_workload` and a durable journal.
Load the baseline and review the preview before committing.

`bigip::compare_declared` compares a declaration with a saved response.
`bigip::rehearse_declared` runs a plan on a device in memory. A
`bigip::DeclarationError` has the reason, and a `bigip::DeclaredApplyError` has the
outcome.

[C++ declared application reference](../../../c-family-api/cpp_declared_example.html) · [Rules and limits](../../protocol/docs/declared.md)

## Use secrets

Give the adaptor a secret resolver through `bigip::Providers::secrets`. Pass a
`bigip::SecretToken` to `Transaction::secret`. The checked transaction resolves
the token when it needs to write, then verifies that the device protects the value.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`, `BIGIP_JOURNAL` and
`SECRETS_DIRECTORY`. Set `BIGIP_CA_FILE` when the device uses a private CA.
Compile the example with libcurl and run
`./write_secret "ltm monitor http" /Common/probe password checkout-probe`.

<!-- example: source bindings/cpp/examples/secret/write_secret.cpp -->

A resolver is a subclass of `bigip::SecretResolver`, or a function such as a lambda. It
returns a `bigip::SecretValue`, or `std::nullopt` if it does not have the secret. This one
reads Vault with cpp-httplib and nlohmann/json:

```cpp
class VaultSecretResolver : public bigip::SecretResolver {
public:
    explicit VaultSecretResolver(httplib::Client client) : client_(std::move(client)) {}

    std::optional<bigip::SecretValue> resolve(const bigip::SecretLookup &lookup) override {
        const auto end = lookup.location.find('#');
        const auto answer = client_.Get("/v1/secret/data/" + lookup.location.substr(0, end) +
                                        (lookup.version ? "?version=" + *lookup.version : ""));
        if (answer && answer->status == 404) return std::nullopt;
        if (!answer || answer->status != 200) throw std::runtime_error("Vault did not answer");
        const auto fields = nlohmann::json::parse(answer->body).at("data").at("data");
        const auto field = fields.find(lookup.location.substr(end + 1));
        if (field == fields.end()) return std::nullopt;
        return field->get<std::string>();
    }

private:
    httplib::Client client_;
};

auto providers = bigip::Providers::in_memory();
providers.secrets(VaultSecretResolver(std::move(client)));
```

An agent that serves more than one application also has a map of names and
permissions. `bigip::SecretAgent` takes a resolver for each kind of source in the map, and
`for_application` gives the resolver for a writer. The next example makes sure that an
agent can supply the secrets of a plan. It shows the size of each value, or the reason
for a refusal.

Compile the example and run it with the path of a map and the path of a manifest.

<!-- example: source bindings/cpp/examples/secret/secrets.cpp -->

You can move a `bigip::SecretValue` but not copy it. Its destructor overwrites the memory.
A failure is a `bigip::SecretError` with a `reason`. The exception of your resolver is
nested in it.

[C++ write reference](../../../c-family-api/cpp_write_secret_example.html) · [C++ agent reference](../../../c-family-api/cpp_secrets_example.html) · [Rules and limits](../../protocol/docs/secrets.md)

## Use any tmsh component

The example reads a pool through tmsh, checks a change on the device, and sends it.
Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`. To use
iControl REST, set `BIGIP_TMSH_TRANSPORT=rest` instead of the known hosts.
Compile the example and run `./tmsh_change /Common/web "Web service"`.

<!-- example: source bindings/cpp/examples/driver/tmsh_change.cpp -->

- **Only the role of the account limits a change**, and nothing is saved until you run
  `save` with the component `sys config`.
- `Driver::read` reads, and `Driver::writer` gives the `bigip::TmshWriter` that changes.
- `transaction` sends commands together or not at all, `merge` sends configuration text such
  as an iRule, and `edit` gives the text of one object to your function.
- A list in the arguments is a list or a group of settings. A `bigip::SecretToken` is the
  place for a secret, and only SSH accepts it.
- The `delivery` of the `bigip::error` tells how far a failed change came.

[C++ reference](../../../c-family-api/cpp_tmsh_change_example.html) · [Rules and limits](../../protocol/docs/tmsh.md)

## Write a driver in C++

To send iControl REST requests with your own HTTP client, make a subclass of
`bigip::Exchange` with a `send` method. It gets a `bigip::RestMessage` and returns a
`bigip::RestAnswer`. The library makes the requests, checks the answers and puts the
value of each secret in the request.

The example uses libcurl. It reads a pool and writes a password to a monitor through
a checked transaction. Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD`,
`BIGIP_JOURNAL` and `SHOP_CHECKOUT_PROBE`. Set `BIGIP_CA_FILE` when the device uses
a private CA. Compile the example with `-lcurl` and run
`./driver /Common/backend /Common/probe checkout-probe`.

<!-- example: source bindings/cpp/examples/transport/driver.cpp -->

A `bigip::transport::Connection` shares the exchange with your program through a
`std::shared_ptr`.

- Send each request one time, with a time limit, and do not follow a redirect.
- If `send` throws an exception, the library reports that the result is not known. The
  exception is nested in the error, and its text is not in the message.
- Do not log the body of a request, because it can contain a secret.

[C++ reference](../../../c-family-api/cpp_driver_example.html)

## Read a pool's configured members

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Compile the example and
run it with the full path of a pool. The view stays valid after the device
closes. If the library cannot resolve the address of a member, the endpoint is
empty.

Use `--with-monitor` to show the monitor policy and the revision. One load reads them
with the members.

<!-- example: source bindings/cpp/examples/adaptor/pool_members.cpp -->

[C++ pool membership reference](../../../c-family-api/cpp_pool_members_example.html)

## Read TCP monitor timing

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. The example reads the
interval, the timeout and the revision together. The two times are in seconds.
The REST and tmsh drivers read TCP monitors only.

```sh
./cpp_monitor_timing /Common/tcp-check
```

<!-- example: source bindings/cpp/examples/adaptor/monitor_timing.cpp -->

## Read a virtual server's configuration

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Save the example below
in the SDK folder, then compile and run it:

```sh
c++ -std=c++17 -Iinclude virtual_configuration.cpp lib/libbigip-control.a -lpthread -ldl -lm -o cpp_virtual_configuration
./cpp_virtual_configuration /Common/frontend
```

The result contains the listener, the optional path of the pool and the paths of
the iRules, with one revision. If the driver does not establish all the fields,
the state is unknown.

To read through tmsh with the same HTTPS account, put `--tmsh` at the end.

<!-- example: source bindings/cpp/examples/adaptor/virtual_configuration.cpp -->

## Rehearse an estate transaction

![C++ rehearses LTM changes and compensation if DNS publication fails.](../examples/estate.svg)

[Build and run the complete
program](../../../c-family-api/cpp_estate_example.html) with the checkout estate
fixture. The program runs in memory and does not write to a device. Use
`--preview` to print the necessary actions and their prerequisites. A rehearsal
prints the blockers, the writes, the final observations and the objects that the
rollback did not put back.

<!-- example: source bindings/cpp/examples/estate/estate.cpp -->

## Plan a two-site canary

![C++ plans an east canary before promotion at both sites.](../examples/canary.svg)

[Build and run the complete
program](../../../c-family-api/cpp_rollout_example.html) with the checkout
release fixture. The planner does not use the bridge program. It returns the
stages, the object changes in dependency order and the traffic weights.

<!-- example: source bindings/cpp/examples/orchestrator/rollout.cpp -->

## Inspect a catalogue route

[Browse iControl REST routes and their
methods](../../../reference/cpp/rest/index.html) for the build instructions and
the command for each route. Set `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD`.

```sh
./cpp_inspect_rest GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend
```

Put query parameters after `--`, as `NAME=VALUE` pairs. The program prints the
HTTP status, all the headers and the original bytes of the body.

<!-- example: source bindings/cpp/examples/driver/inspect_rest.cpp -->
