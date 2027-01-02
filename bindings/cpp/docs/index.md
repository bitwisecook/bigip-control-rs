# BIG-IP C++ binding

[Getting started](getting-started.md) · [Read a snapshot](read-a-snapshot.md) · [Check a change](check-a-change.md) · [Errors and recovery](errors-and-recovery.md) · [Shared architecture](../../../docs/design/workspace.md)

[Read-only archive drivers](../../../reference/cpp/archive/index.html)

[Browse tmsh commands and topics](../../../reference/cpp/tmsh/index.html).

[API and driver coverage](../../coverage.md)

[Manual index](../../README.md) · [Source](../manual.dox)

The typed C++ API and `bigip::invoke` run in your process through
the native C SDK library. From the source checkout, set `BIGIP_SDK`
to the extracted SDK directory. On Linux, run

```sh
c++ -std=c++17 -I"$BIGIP_SDK/include" bindings/cpp/examples/layers.cpp \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o layers-cpp
```

See [build and install](../../../docs/build-bindings.md#install-from-a-bundle)
for platform linker options.

cpp/bigip.hpp includes all the headers of the typed API. Each layer has its own
header in the folder [bigip](../bigip), with the same names as the
[C headers](../../c/docs/index.md#headers-for-each-layer). Each C++ header
includes the C header of its layer. The examples and the tests are in folders
with the same names as the layers.

<a id="run-one-bridge-request"></a>

## Run one offline request

```cpp
#include "cpp/bigip.hpp"
#include <iostream>

int main() {
    // Run an offline request. The native library returns JSON.
    const auto response = bigip::invoke(
        R"({"version":1,"operation":"monitor_policy","input":"/Common/tcp"})");
    std::cout << response << '\n';
}
```

bigip::invoke returns the JSON reply as a std::string. Use a JSON library to
read the result or the error. If the library cannot return a reply, the
function throws std::runtime_error. If the request contains a NUL byte, it throws
std::invalid_argument.

Run doxygen c/Doxyfile from the binding folder to make the Doxygen manual.

## Compose drivers for one authority

[Driver rules and cache limits](../../../docs/design/api/adaptor.md#driver-composition-diagram)
· [Driver declarations](../bigip/control.hpp)
· [Complete fixture](../tests/adaptor/adaptor_test.cpp)

<a id="cpp-driver-tree"></a>

<!-- diagram: linked driver-composition -->

![The adaptor receives one driver for an authority. An optional cache wraps the ordered children.](../../../docs/design/diagrams/driver-composition.svg)

Get a `bigip::adaptor::Device` from its adaptor. Give the
authority map one driver for each device. The ordered driver selects the
route. The children must address the same device.

<a id="cpp-compose-rest-and-tmsh"></a>

The example uses a REST driver and a tmsh driver that you already created.

```cpp
using namespace std::chrono_literals;

// Use REST first, and then tmsh. A cache in front of the two keeps an object for one second.
const auto ordered = bigip::Driver::ordered({rest, tmsh});
const auto cached = ordered.cached(1s, 1024 * 1024);
bigip::Drivers drivers;
drivers.add("east-a", cached);
const auto adaptor = bigip::adaptor::Adaptor::open(drivers);
const auto device = adaptor.device("east-a");

// `load` always reads from the device. `load_kept` can give the object from the cache.
const auto fresh = device.load(selection);
const auto recent = device.load_kept(selection, 1s);
```

Both reads are synchronous. The second can reuse an observation if its age
is below both limits. Use a fresh view to check a change. The adaptor always
uses fresh evidence for transaction baselines, readback and recovery.

`bigip::Estate` has the same `load` and `load_kept`. `device.names<ltm::Pool>()`
reads the names of a kind without the settings, and `names_kept` accepts a
kept answer. `view.read_at()` gives the time of the oldest answer in the view.

`device.caches()` gives the entries, hits and misses of each cache. A cache does
not see a change by another program. Call `device.clear_caches()` after such a
change. If an authority has two drivers of one type, give one of them another
name with `named`. A recovery needs the name that the run had.

## Open an adaptor and change a pool

[`control.hpp`](../bigip/control.hpp) is the front door. Make a connection to
each authority, a driver over each connection, and open an adaptor for the
drivers. Then get the device of an authority, load objects into a view, and
change them through a transaction. A transaction gives a durable run and its
outcome.

```cpp
// Connect to the device with your own HTTP client, and open an adaptor for it.
const auto connection = bigip::transport::Connection::exchange(std::make_shared<CurlDriver>());
bigip::Drivers drivers;
drivers.add("east-a", bigip::Driver::rest(connection));
const auto adaptor = bigip::adaptor::Adaptor::open(drivers);
const auto device = adaptor.device("east-a");

// Change the ratio of a member in a draft. This step sends nothing.
auto tx = device.transaction("change-42");
tx.edit<ltm::Pool>("/Common/checkout").members()["web1:80"].ratio(5);

// Read the pool, and compare it with the draft.
tx.load();
const auto preview = tx.preview();

// Send the change, and wait for a maximum of 30 seconds.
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

- Each handle owns its object of the library. You can move it but not copy it. A
  `View`, a `Key` and a typed object share their data, so you can copy them.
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
  `bigip::Statistics` has a sample for each object, with its key and its exact values, and
  diagnostics for unmatched rows and rejected fields.
  Add `Driver::tmctl(shell)` alongside a REST or tmsh configuration driver to select tmctl in
  statistics driver order. Time and counter epoch are empty until the source can prove them.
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
`bigip::model::ltm`. Each kind of object has a class, and each field is a
function with its own type. `catalogue.hpp` includes all the headers, and
[`kinds.hpp`](../bigip/model/kinds.hpp) has the rules.

This example goes from a virtual server to its certificate and its key. It
shows the serial number, and tells if the two match:

<!-- example: source bindings/cpp/examples/adaptor/certificate_path.cpp -->

Include the header of each module that you follow a link to. The example needs
`sys.hpp`, because the certificate and the key are `sys` objects.

### Load and find objects

| Call | Result |
| --- | --- |
| `device.load<ltm::Virtual>({"default-pool"})` | A view with all the virtual servers, and the pools at the end of the links |
| `device.load(ltm::Pool::named("/Common/web"))` | A view with one object |
| `view.at<ltm::Pool>("/Common/web")` | The object. It throws `not_found_error` if the device does not have it |
| `view.find<ltm::Pool>("/Common/web")` | A `std::optional` with the object |
| `view.all<ltm::Pool>()` | A `std::vector` with each object of the kind |
| `view.objects()` | Each object, of any kind. `object.as<ltm::Pool>()` gives its type |

`find` and `all` also throw `not_loaded_error` if the load did not read the
kind. An empty result is thus a proof that the device has no such object. A view
and an object are cheap to copy, and an object keeps its view.

### Read fields

- A field gives a `std::optional`, which is empty when the field is not set. A
  field that the load did not read throws `not_loaded_error`. An absent value
  never looks empty.
- An address, an endpoint and a network are a `bigip::Address`, a
  `bigip::Endpoint` and a `bigip::Network`.
  The destination of a monitor, such as `*:80`, is a `bigip::ProbeTarget`. `to_string` gives their text. A time
  is a `std::chrono::system_clock::time_point`. `enabled` and `disabled` are a
  `bool`.
- A field with a fixed set of words gives a `Word` of an `enum class`, and a
  `switch` takes it. A later version of BIG-IP can give a new word. The enum is
  then `unrecognised`, and `text()` has the word.
- A field with a link gives a `Link`, which works like a pointer. It is false if
  the field is not set. `*` and `->` give the other object, or throw the reason
  why the view does not have it. `name()` works without the object.
- A field with more links gives `Links`. `objects<ltm::ProfileClientSsl>()`
  gives the objects of one kind. If the links have settings, such as the side of
  a profile, a second function gives them, such as `profiles_entries()`.
- A field of parts, such as `pool.members()`, gives `Parts`: a range of the
  objects, with `at(name)` and `find(name)`.
- `object.used_by()` gives the objects with a link to this one, and
  `object.parent()` gives the owner of a part.

### Change objects

```cpp
namespace ltm = bigip::model::ltm;

// Load the pool, and open a transaction. The next steps change only the draft.
const auto pool = device.load(ltm::Pool::named("/Common/checkout")).at<ltm::Pool>("/Common/checkout");
auto tx = device.transaction();

// Set the description, and give the number of active members its default.
tx.edit(pool).description("checkout").clear_min_active_members();

// Change one member. The other members stay as they are.
tx.edit(pool).members()["web1:80"].ratio(5);

// Give the pool a monitor. The program needs only the name of the monitor.
using bigip::model::MonitorRule;
tx.edit(pool).monitor(MonitorRule::all_of({ltm::MonitorHttp::named("/Common/http")}));

// Send all the changes together. If the device refuses one, it changes nothing.
const auto outcome = tx.commit();
```

- An edit has a function for each field that a program can change, and a
  `clear_` function. A field that the device sets has neither.
- A field with a link takes an object, a name such as
  `ltm::Pool::named("/Common/web")`, or another link. Another kind does not
  compile, or throws `invalid_error` if the field takes more than one kind.
- `tx.add<ltm::Pool>("/Common/new")` creates an object and gives its edit.
  `tx.remove(pool)` deletes an object. `edit.members().remove("web1:80")`
  removes one member.
- An edit borrows its transaction.

### Know the device and the account

`device.identity()` gives the version and the build. `device.access()` gives the
roles of the account, and tells if it sees all the partitions. With
`LoadOptions::partial`, a load continues if the device refuses a kind, and
`view.refused()` gives each kind with its error.

The tests [kinds_test.cpp](../tests/model/kinds_test.cpp) and
[links_test.cpp](../tests/model/links_test.cpp) use these calls. After a change
of the catalogue, `bigip-control-generate cpp bindings/cpp/bigip/model` writes
the headers again.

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

## Search a pinned inventory

Use a typed search query on an existing `InventorySnapshot`. Every predicate
must match. The returned scan can outlive the snapshot and supports the same
local continuation API as an inventory scan.

```cpp
using Search = bigip::InventorySearchQuery;
auto scan = snapshot.search({{
    Search::Name{"chekout", 1},
    Search::Address{"192.0.2.1", "destination", std::uint32_t{42}},
}, "ltm/virtual", "Common"});
auto page = scan.page(50);
```

The domain number matches the explicit domain written in the observation.
Use `Search::UnqualifiedDomain{}` for values with no written domain, or leave
the selector at its default to search all route domains. If coverage is
incomplete, an exhausted scan can still omit unseen matches.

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

## Count scoped persistence records

Call `Device::persistence_count` through a protected tmsh driver. Use a
`PersistenceClient`, `PersistenceNode` or `PersistencePoolMember` selector.
`parse_address` keeps an explicit route domain, including zero.

```cpp
const auto count = device.persistence_count(bigip::adaptor::PersistencePoolMember{
    "/Tenant/App/web", bigip::parse_address("2001:db8::1%0"), 8443
});
```

The observation owns its query and physical member identity, with an exact
`std::uint64_t` count and nanosecond read-start time. An incomplete reply or
a member change throws `bigip::integrity_error`. Pass a `bigip::Call` to
cancel the wait. [Shared persistence contract](../../protocol/docs/connection-sample.md#count-scoped-persistence-records)

## Find workload associations

Call `Estate::workload_associations` with a `WorkloadId` to look up its objects,
or with an `AssociationObject` to find workloads related to an
authority-qualified `Key`. A part key preserves the parent, so two members
with the same name in different pools remain distinct.

Pass an `AssociationResolver` lambda that returns a collection of
`AssociationSource` values. It executes on the calling thread and can check
`AssociationProgress::active()` while it reads names, descriptions or a
registry. A resolver exception is nested in the typed SDK exception. The
returned `AssociationReport` owns the original selector, source observations,
keys and strings.

Each source reports its revision, any coverage gap, and its own relationships.
A partial source with no rows can have an unknown revision. Distinct definite
relationships can coexist. An ambiguous row instead carries its own reason.
The report gives evidence for navigation and never grants write authority.

## Read RRD history

Use a connected REST driver with access to the device utility. The request names
one fixed dataset and a window of Unix seconds. The returned values own their
storage and use `std::optional<double>` for samples the archive could not
supply.

```cpp
const auto history = rest.rrd_history({
    bigip::RrdDataset::connections, start_unix, end_unix, 60
});
for (const auto &row : history.rows) {
    if (row.values[0]) {
        std::cout << row.unix_seconds << ": " << *row.values[0] << '\n';
    }
}
```

The sample identifies the verified member and software build. Its two columns
match the value order, and `observed_step_seconds` records the spacing the RRD
returned when it can be established. Pass a `Call` through `RequestOptions`
to bound or cancel the wait.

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

## Deploy an AS3 tenant or an application of FAST

`Device::as3_workload` plans one tenant of an AS3 declaration as a transaction.
AS3 owns the full partition of the tenant, and deletes each object that is there
and not in the declaration. Call `compare` before the preview: only a comparison
on the device shows what AS3 changes.

```cpp
// Make a transaction for the tenant. This step does not use the device.
auto change = device.as3_workload(declaration, "Shop", "example-shop");

// Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
change.compare();
for (const auto &review : change.tenant_reviews()) {
    for (const auto &item : review.changes) std::cout << item.effect << ' ' << item.path << '\n';
}
```

`TenantChange::key` finds the object in a view. For FAST, `Device::fast_render`
renders a template, and `Device::fast_workload` plans the application. AS3
deploys it with the other applications of the tenant. The
[example](../examples/adaptor/as3_tenant.cpp) has all the steps. The
[guide](../../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

## Read an AS3, FAST or DO document

The headers below `bigip/document/` have a namespace for each engine: `as3`, `onboarding` (DO), `fast`, `iapps`,
`iapps_lx` and `declarative_api`. Each block of a document has its class, and each property is a method with its type.
No call here uses a device.

```cpp
namespace as3 = bigip::document::as3;

// Read the declaration, and show what does not follow the types of AS3.
const auto declaration = as3::parse(json);
for (const auto &finding : declaration.findings()) std::cout << finding.text << '\n';

// Find each HTTPS service, in all tenants and applications, and follow its link to a pool.
for (const auto &service : declaration.all<as3::ServiceHttps>()) {
    // The link is false if the service has no pool.
    if (const auto pool = service.pool()) std::cout << *pool << ": " << pool->load_balancing_mode() << '\n';
}
```

- A name is in snake case: `serverTLS` is `server_tls`.
- A property that is not there gives its default, or an empty `std::optional`.
- A read of a value of a wrong type, and a read of a link to nothing, throw a class of `bigip::Error`.
- A property with values of more than one form is a `Value`. `value->object<as3::TlsServer>()` gives the form that you need.

[Example](../examples/document/as3_service.cpp)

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
// Finds secrets in Vault. The location has the path, "#", and the name of the field.
class VaultSecretResolver : public bigip::SecretResolver {
public:
    explicit VaultSecretResolver(httplib::Client client) : client_(std::move(client)) {}

    std::optional<bigip::SecretValue> resolve(const bigip::SecretLookup &lookup) override {
        const auto end = lookup.location.find('#');
        // Read the secret. If the plan names a version, read that version.
        const auto answer = client_.Get("/v1/secret/data/" + lookup.location.substr(0, end) +
                                        (lookup.version ? "?version=" + *lookup.version : ""));
        // An empty result tells the library that Vault does not have the secret.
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

// Give the resolver to the adaptor. The library asks it just before it sends a secret.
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

## Draft workloads

`Device::workload()` compiles a native workload with a role-to-authority
map. Use `declared_workload()` for the built-in Declarative API. Use
`iapp_creation()` or `iapps_lx_creation()` to draft those workload types
with reviewed templates and protected input tokens. These methods return a
device transaction. Load and review its preview before you admit a run.
Use `workload_status()` to read device-reported state for a native workload. It
gives an `ObjectStatus` for each object and entry that the workload writes.

[Workload engine design](../../../docs/design/layers.md#engines)
· [Draft fixture](../tests/adaptor/adaptor_test.cpp)

## Review Declarative Onboarding

Use `Device::onboarding_extension()` to read the installed extension and its
schema range. Use `onboarding_task(uuid)` to read an existing task. The result
owns its fields and has an `OnboardingTaskState`, optional result code and
optional message identifier. Both reads use the configured device and leave
the task unchanged.

```cpp
const auto extension = device.onboarding_extension();
const auto task = device.onboarding_task(uuid);
if (task.state == bigip::OnboardingTaskState::failed && task.result_code) {
    std::cerr << "DO task " << task.id << " returned " << *task.result_code << '\n';
}
```

Use `onboarding_preview()` to review the scope and `onboarding_changes()` to
compare native fields:

```cpp
// Show what the deployment would change outside the document.
for (const auto &effect : device.onboarding_preview(document).side_effects) {
    std::cout << effect.text << '\n';
}
// Show each native field that the deployment would change. A secret has no values.
for (const auto &field : device.onboarding_changes(document).fields) {
    if (field.effect == "change" && field.key) {
        std::cout << field.key->name() << ' ' << field.field << '\n';
    }
}
```

Use `onboarding()` with the reviewed document and a versioned `SecretToken` to
draft a checked device transaction.

### Read and change the baseline

These methods do not need Declarative Onboarding:

```cpp
// Wait until the device can take a change.
if (!device.baseline_readiness().configuration_ready) return;
// Show the DNS servers. Empty means that the device did not give the list.
for (const auto &server : device.dns_settings().name_servers.value_or(std::vector<std::string>())) {
    std::cout << server << '\n';
}
// Change the DNS servers only. The search domains stay as they are.
bigip::DnsSettings settings;
settings.name_servers = {"192.0.2.53", "192.0.2.54"};
auto change = device.network_baseline(settings);
// Read the device, then look at the preview before the commit.
change.load();
if (change.preview().ready()) change.commit();
```

`license_status()` and `software_inventory()` read the licence, the images and the
boot volumes. `provisioning()`, `software_install()` and `extension_install()` draft
the other changes of the baseline.

[Onboarding and baseline design](../../../docs/design/device-onboarding.md#configure-the-device-with-declarative-onboarding)
· [C++ fixture](../tests/adaptor/adaptor_test.cpp)

## Coordinate an estate stage

Open an `Estate` from the adaptor that owns the configured authorities and
journal. Use `transaction()` with the authority order. Attach unsubmitted
device drafts with `use_draft()` or compile a native workload with
`use_workload()`. Read `preview()` before preparing the stage.

`prepare()` stops before the durable decision. Use `commit()` to record the
decision and switch the participants, or `stop()` to abort before the
decision. Keep the stage ID and reopen the same journal before using
`status()` or `recover()` after a lost reply. The implementation uses the same
Rust coordinator as the C API.

```cpp
// Show the preview of each device before the change.
for (const auto &[name, preview] : stage.preview().participants) {
    std::cout << name << ": " << preview.changes().size() << " changes\n";
}
// Switch the devices, and show the result of each one in the order of the switches.
for (const auto &outcome : stage.commit()) {
    std::cout << outcome.name << (outcome.committed ? " committed\n" : " not committed\n");
}
// Read the stage from the journal. A new process can do this with the same ID.
const auto status = estate.status(id);
if (status.first_failure) std::cout << status.first_failure->message << '\n';
```

`config_sync_preview()` and `config_sync_apply()` take a `ConfigSyncIntent`: the
writer, the commit that the peers have, and the group with its new commit.
`ConfigSyncPreview::blocked` names each peer that stops the push, and the reason.

### Store a report

Each report of `bigip/report.hpp` owns its data. To store one, use the method with
`_json` at the end of its name, such as `status_json()`. The `parse()` of the
report reads that text later, without a device:

```cpp
// Keep the status as text, and read it again.
const std::string stored = estate.status_json(id);
const auto stages = bigip::StageStatus::parse(stored);
```

[Estate transaction design](../../../docs/design/layers.md#estate-transactions)
· [Two-participant fixture](../tests/adaptor/adaptor_test.cpp)
· [ConfigSync and report fixture](../tests/adaptor/report_test.cpp)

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
release fixture. The planner returns the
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

## Export original RRD files

Implement `bigip::RrdArchiveProvider` and pass it to `Device::rrd_archive`
with the expected authority, appliance and boot and a byte ceiling.
`RrdArchiveWriter` accepts raw chunks during the copy callback. Check
`active()` during a long copy and stop when `append()` refuses a chunk.
The provider runs on the calling thread. Provider exceptions become nested
causes of typed SDK errors.

The returned `RrdArchive` owns its original file bytes and receipt. It can
outlive the device, provider and call.

A qualified provider must resolve the fixed dataset on the verified build,
open the canonical regular file without following a symlink, bound the read
and prove a consistent snapshot. The SDK checks identity, boot, byte count,
digest and header before exposing the image.

## Inspect configured TLS findings

Load `sys/file/ssl-cert`, both SSL profile kinds and any custom cipher groups
and rules the profiles depend on. These calls use the loaded view without
device requests. A certificate file can contain multiple entries. An SCF
can name a file while leaving its certificate details unread.

Use `bigip::tls::certificate_findings(view)` for certificates and unread
files, and `bigip::tls::ssl_profile_findings(view)` for the effective profiles.
Each result owns its strings and rows. An empty optional group list is unknown.
An engaged empty vector means no post-quantum group.

## Read configured certificate expiry

Load `sys/file/ssl-cert` into a device view, then call `bigip::tls::certificate_expiry_inventory(view)`
from `bigip/tls.hpp`. The projection reads the view in memory. The returned value owns its keys and metadata. Inspect each row’s `std::variant` for a timestamp or a typed unavailable reason.

The inventory carries the view authority, observation time if known, and
whether the read covered all certificate files. An empty complete inventory
means the view established absence. A limited or refused read retains its
coverage separately from each file’s expiry. A key, bundle detail, or TLS
handshake is outside this projection. The expiry describes the configured file.

## Read an exact TCP connection

`bigip::stats::TcpSampler` retains a native tmsh connection and an enrolled
physical member, TMOS version and build. A `TcpTuple` takes both literal
client-side endpoints, ports and explicit route domains, including zero.

Use `exact` for the tuple and member, `owned` to check a reviewed floating
group, or `listener` to verify the named virtual and virtual address.
Set `TcpListenerScope::owner` for a floating listener and leave it empty
for a local-only listener. The owner scope holds the full group path,
local CM name and complete peer set. Ownership modes require protected
management replies.

The sample owns its values and carries a variant of `TcpAbsent`,
`TcpConnection` or `TcpAmbiguous`. The unique row uses optionals for the
two independent server-side endpoints. Pass `RequestOptions` for
credentials, a call deadline or cancellation. Refusals raise typed BIG-IP
exceptions.

[Runnable C++ test](../tests/adaptor/tcp_sample_test.cpp) ·
[Listener binding contract](../../../docs/design/agent-sdk-acceptance.md#verify-the-exact-listener-binding)

## Verify a fleet TLS rollout

Pass the approved `Rollout`, `ConfiguredInventory` and independent
`HandshakeProof` values to `bigip::tls::rollout::verify_rollout()` from
`bigip/tls_rollout.hpp`. The library verifies the supplied evidence in
memory and returns an owned `Verification` with typed fleet holds and
per-selection results.

```cpp
auto result = bigip::tls::rollout::verify_rollout(approval, inventory, proofs, now_unix_seconds);
if (result.complete) {
    // Every approved physical serving path has matching evidence.
}
```

A held rollout returns a normal verification value. Malformed input throws
the binding’s typed error. Keep the approved order and supplied evidence in
the caller’s workflow state.

[Runnable C++ test](../tests/adaptor/tls_rollout_test.cpp) ·
[Fleet evidence contract](../../../docs/design/agent-sdk-acceptance.md#reconcile-the-fleet-tls-rollout)

## Probe an application over HTTP

Call `bigip::transport::http::observe()` with the reviewed scope and vantage,
a literal socket address and the application authority. The authority supplies
the name for TLS verification. HTTP/1.x also accepts a separate Host override.

```cpp
namespace http = bigip::transport::http;
// Send one request to this address, and make sure that the certificate has this name.
http::Request request;
request.vantage = "support-eu1";
request.scope_revision = "checkout-v2";
request.endpoint = "192.0.2.10:443";
request.authority = "checkout.example";
request.resource = "/health";
request.protocol = http::Protocol::http3;
request.timeout = std::chrono::seconds(2);
const auto result = http::observe(request);
// Show the status and the address that answered.
std::cout << result.status << " from " << result.peer << '\n';
```

The default TLS policy verifies against public Web PKI roots. For private
trust use `http::Tls` with an exclusive CA bundle and, optionally, the expected
leaf SHA-256. The result owns its peer, time and retained headers. HTTP error
and redirect statuses are returned as evidence. Transport and verification
failures throw the corresponding `bigip::error`. The client sends one request,
and an HTTP/3 failure does not open a TCP connection.

## Attribute a live TLS socket to a native listener

Use the protected `bigip::stats::TcpSampler` with the enrolled member.
Pass a `TlsListenerProbe` containing the literal endpoint, verification
name, explicit root PEM, SNI mode, reviewed route domain and timeout. The
probe can also carry a leaf SHA-256 pin.

```cpp
const TcpListenerScope listener{"/Common/checkout", "/Common/192.0.2.2", std::nullopt};
const auto evidence = sampler.observe_tls_listener(probe, listener, options);
const auto &row = std::get<TcpConnection>(evidence.sample.result);
```

The result owns its handshake and actual socket addresses. The SDK reads the
row while the verified socket is still open and throws a typed SDK error
when the match is absent or ambiguous. Supply the reviewed owner for a
floating address.

## Probe a serving TLS listener

```cpp
auto evidence = bigip::tls::probe_handshake(endpoint, verification_name,
    bigip::tls::Sni::omit, ca_pem, std::chrono::seconds{3});
```

Include `bigip/tls.hpp`. The endpoint is a literal socket address with port.
Use `Sni::send` to send the same DNS name as SNI. Both modes verify the name
using the supplied PEM trust roots. Errors from the probe use the native
`bigip::error` taxonomy.

The returned value owns the leaf DER and trust-root-set fingerprint. Establish
the physical serving member separately before submitting a fleet rollout proof.

[Native C++ test](../tests/transport/tls_handshake_test.cpp) ·
[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Inspect a verified TLS connection

Use `bigip::tls::with_verified_connection` from `bigip/tls.hpp` to keep a
verified socket open while matching its connection row.

```cpp
// Do a TLS handshake. The library calls the function while the connection is open.
auto [handshake, sample] = bigip::tls::with_verified_connection(
    endpoint, verification_name, bigip::tls::Sni::omit, ca_pem,
    std::chrono::seconds{3}, [&](const bigip::tls::LiveConnection &live) {
        // Find the same connection on the device, in the time that is left.
        const bigip::stats::TcpTuple tuple{
            {live.local.ip, live.local.port, client_route_domain},
            {live.peer.ip, live.peer.port, listener_route_domain}};
        bigip::Call call(live.remaining());
        return sampler.exact(tuple, {&providers, &call});
    });
```

The callback can send an approved request using `write()`, `flush()` and
`read()`. Each operation uses the same deadline. Use `remaining()` to bound
external work. The socket closes on return. A callback exception is rethrown
after closure. Success returns owned handshake evidence and the callback's
value. A callback with no return value yields just the evidence.

[Native C++ inspection test](../tests/transport/tls_inspection_test.cpp) ·
[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Collect a fleet TLS receipt

Use `bigip::tls::serving_trust_revision()` to record the approved PEM roots.
Pass the reviewed rollout, path, enrolled literal endpoint and roots to
`bigip::tls::observe_serving()`. The synchronous callback receives a
`LiveConnection` and returns `ServingAttribution` with the independently
observed member and selector digest. Return empty fields for unknown
observations. The helper owns the receipt and propagates callback exceptions
after closing the connection.

Pass the returned `HandshakeProof` and an independent configuration
inventory to `bigip::tls::rollout::verify_rollout()`.

[Installed C++ fixture](../tests/transport/tls_serving_test.cpp) ·
[Serving evidence contract](../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Stream a verified encrypted UCS

Construct a `bigip::adaptor::EncryptedUcsRequest` with the reviewed physical
member ID, TMOS version and build, and the acknowledged archive basename,
size and SHA-256 digest. Supply a private staging stream with a byte ceiling.

```cpp
const auto receipt = device.download_encrypted_ucs(request, max_bytes, staging, call);
```

Publish staging once this call returns the verified receipt and the caller has
finished closing the output. Dispose of staging if a
`bigip::error` or stream failure occurs. See the [Adaptor transfer
contract](../../../docs/design/api/adaptor.md#stream-a-verified-encrypted-ucs).
