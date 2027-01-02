# Get started with BIG-IP in C++

[Native C++ reference](../../../c-family-api/cpp_binding.html) ·
[Shared workflow](../../../docs/guides/binding-workflows.md) ·
[Adaptor design](../../../docs/design/api/adaptor.md)

Read a saved listener, check a pool change and rehearse a checkout release.
Run the examples from the source checkout or unpacked manual. They use local
files and in-memory fixtures. They need no BIG-IP address or credentials.

## Set the SDK location

Set `BIGIP_SDK` to the matching C/C++ SDK root. It contains `include`
and `lib/libbigip-control.a`. Define this helper for the commands below.
On macOS, add `-framework Security -framework CoreFoundation -framework SystemConfiguration`
before `-o`.

```sh
compile_fixture() {
  c++ -std=c++17 -I"$BIGIP_SDK/include" "$1" \
    "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o "$2"
}
```

## Read a saved listener and TLS association

Use the [archive example](../examples/adaptor/archive.cpp) to follow the
listener in the [saved SCF](../../../fixtures/archive-objects.scf). Look for
`2001:db8::10%0.443` and default pool `/Tenant/App/backend`.

```sh
compile_fixture bindings/cpp/examples/adaptor/archive.cpp archive
./archive scf fixtures/archive-objects.scf
```

<a id="saved-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

Use the [certificate path example](../examples/adaptor/certificate_path.cpp)
with the [synthetic UCS](../../../fixtures/tls-path/backup.ucs). Its
[saved configuration](../../../fixtures/tls-path/bigip.conf) shows
`/Shop/checkout` at `192.0.2.10:443` with client SSL profile `/Shop/shop-tls`.
The example follows the profile to its certificate and key. This checks an
association in a saved file without contacting a device.

```sh
compile_fixture bindings/cpp/examples/adaptor/certificate_path.cpp certificate-path
./certificate-path fixtures/tls-path/backup.ucs /Shop/checkout
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[Native archive walkthrough](../../../c-family-api/cpp_archive_example.html) ·
[Native certificate path](../../../c-family-api/cpp_certificate_path_example.html) ·
[Observation](../../../docs/glossary.rst#term-Observation)

## Check a pool change and keep the run ID

The [checked pool example](../examples/adaptor/checked_change.cpp) loads a
baseline, previews a ratio change from 2 to 5, and verifies 5 after commit.
The inverse returns the ratio to 2 and leaves the neighbour at 1.
These native calls are synchronous.

<a id="check-pool-preview"></a>

<!-- example-links: checked-change-cpp -->

```cpp
tx.load();
const auto preview = tx.preview();
```

```sh
compile_fixture bindings/cpp/examples/adaptor/checked_change.cpp checked-change
./checked-change
```

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

After an uncertain reply, open the original run on the same journal before
you advance. Use the run ID from the error or transaction. The handles release their native resources at scope exit.
See [Errors and recovery](errors-and-recovery.md) and the
[native checked-run walkthrough](../../../c-family-api/cpp_checked_run_example.html).

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/https_listener.cpp) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
compile_fixture bindings/cpp/examples/adaptor/https_listener.cpp https-listener
./https-listener
```

```text
192.0.2.10:443 shop.example.test -> /Common/192.0.2.21:8080 ratio 1
192.0.2.10:443 store.example.test -> /Common/192.0.2.21:8080 ratio 3
After the removal: /Common/other
```

The first line is the result of the creation. The second line shows the new
site name and the new ratio. The last line has only the pool of another
application, which the program does not change.

The program uses a simulated device. The profile uses the certificate and
key of its parent profile. The program does not install a certificate or a
private key, and no client connects to the virtual server.

## Rehearse checkout publication and rollback

Use the [estate example](../examples/estate/estate.cpp) and the shared
[rehearsal input](../../../fixtures/estate/checkout-rehearsal.json).
The preview lists six changes. The deployment applies them and reports
`mode complete`. The second fixture rejects the Wide IP publication, restores
the five earlier writes in reverse order and reports `mode rolled_back`.

```sh
compile_fixture bindings/cpp/examples/estate/estate.cpp estate
./estate --preview fixtures/estate/checkout-rehearsal.json
./estate fixtures/estate/checkout-rehearsal.json

jq '. + {reject: .manifest.publication}' fixtures/estate/checkout-rehearsal.json > checkout-refused.json
./estate checkout-refused.json
```

<a id="checkout-release-flow"></a>

<!-- diagram: linked plan-flow -->

![The plan orders the changes. A connected executor needs current evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[Native estate walkthrough](../../../c-family-api/cpp_estate_example.html) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

## Compare the checkout plan with saved configuration

Use the [estate reader](../examples/estate/estate_readers.cpp) to compare
the checkout manifest with a [saved SCF](../../../fixtures/estate/checkout.scf).
The manifest selects `east-a` as the writer of authority `east`, and `dns-a`
as the writer of authority `dns`. The example attaches the archive to
`east`, the authority key in the manifest. The DNS objects use a different
authority.

<a id="cpp-checkout-saved-preview"></a>

![The saved east SCF supplies listener and pool evidence. DNS steps stay blocked while their authority has no reader.](../examples/estate/estate-readers.svg)

The fixture wraps the manifest in a rehearsal input. Extract the `manifest`
object before you pass it to the reader. Use `jq` and the SDK setup above.

```sh
jq '.manifest' fixtures/estate/checkout-rehearsal.json > checkout-manifest.json
compile_fixture bindings/cpp/examples/estate/estate_readers.cpp estate-readers
./estate-readers checkout-manifest.json fixtures/estate/checkout.scf east
```

The example creates an archive driver for `east` and passes it to
[`Drivers::preview`](../../../c-family-api/classbigip_1_1Drivers.html#drivers_preview_cpp).
The preview reads the configured authorities and reports the observed steps.

<a id="cpp-checkout-reader-scope"></a>

```cpp
bigip::ArchiveOptions options;
options.format = "scf";
bigip::Drivers drivers;
drivers.add("east", bigip::Driver::archive(bigip::transport::Connection::file(snapshot), options));
const auto preview = drivers.preview(manifest);
```

The SCF confirms the east monitor, pool and listener values in the saved
file. Expect three `already_satisfied` rows for those objects. All three DNS
steps are `blocked`. The preview reports `no driver for this authority` for
each DNS object, so their state is unknown.

```text
preview already_satisfied east /Common/checkout
preview blocked dns /Common/checkout.example.net
```

Use current reads from both authorities and confirm the live serving path
before you approve DNS publication. In a sync-failover group, verify each
peer's convergence to the intended writer revision first.

[Native estate reader walkthrough](../../../c-family-api/cpp_estate_readers_example.html) ·
[Map the checkout authorities](../../../docs/design/checkout-workload.md#estate-placement) ·
[Onboarding and estate readiness](../../../docs/design/device-onboarding.md)

## Evidence for connected use

- **HTTPS listener.** The archive exercises read a saved association. The pool
  fixture exercises a checked edit and inverse. A connected walkthrough must
  verify protected asset installation, HTTPS, the update and ordered removal
  of unused assets. Capture the matching client reply, Configuration utility
  and exported SCF. See [Acceptance evidence](../../../docs/design/acceptance-evidence.md).
- **Grouped LTM and BIG-IP DNS.** The rehearsal uses one LTM writer and one DNS
  writer. It has no ConfigSync, failover or DNS propagation. A connected
  run needs a designated LTM writer and independent convergence evidence
  from each peer. Verify the serving path before publication on the GTM
  writer. Use the [grouped design](../../../docs/design/checkout-workload.md#add-an-ha-pair).
