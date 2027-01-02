# Get started with BIG-IP in C

[Native C reference](../../../c-family-api/index.html) ·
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
  cc -std=c11 -I"$BIGIP_SDK/include" "$1" \
    "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o "$2"
}
```

## Read a saved listener and TLS association

Use the [archive example](../examples/adaptor/archive.c) to follow the
listener in the [saved SCF](../../../fixtures/archive-objects.scf). Look for
`2001:db8::10%0.443` and default pool `/Tenant/App/backend`.

```sh
compile_fixture bindings/c/examples/adaptor/archive.c archive
./archive scf fixtures/archive-objects.scf
```

<a id="saved-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

Use the [certificate path example](../examples/adaptor/certificate_path.c)
with the [synthetic UCS](../../../fixtures/tls-path/backup.ucs). Its
[saved configuration](../../../fixtures/tls-path/bigip.conf) shows
`/Shop/checkout` at `192.0.2.10:443` with client SSL profile `/Shop/shop-tls`.
The example follows the profile to its certificate and key. This checks an
association in a saved file without contacting a device.

```sh
compile_fixture bindings/c/examples/adaptor/certificate_path.c certificate-path
./certificate-path fixtures/tls-path/backup.ucs /Shop/checkout
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[Native archive walkthrough](../../../c-family-api/c_archive_example.html) ·
[Native certificate path](../../../c-family-api/c_certificate_path_example.html) ·
[Observation](../../../docs/glossary.rst#term-Observation)

## Check a pool change and keep the run ID

The [checked pool example](../examples/adaptor/checked_change.c) loads a
baseline, previews a ratio change from 2 to 5, and verifies 5 after commit.
The inverse returns the ratio to 2 and leaves the neighbour at 1.
These native calls are synchronous.

<a id="check-pool-preview"></a>

<!-- example-links: checked-change-c -->

```c
check(bigip_transaction_load(tx, NULL, &error), "load baseline", &error);
check(bigip_transaction_preview(tx, &preview, &error), "preview", &error);
```

```sh
compile_fixture bindings/c/examples/adaptor/checked_change.c checked-change
./checked-change
```

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

After an uncertain reply, open the original run on the same journal before
you advance. Use the run ID from the error or transaction. Free each owned handle when it is no longer needed.
See [Errors and recovery](errors-and-recovery.md) and the
[native checked-run walkthrough](../../../c-family-api/c_checked_run_example.html).

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/https_listener.c) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
compile_fixture bindings/c/examples/adaptor/https_listener.c https-listener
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

Use the [estate example](../examples/estate/estate.c) and the shared
[rehearsal input](../../../fixtures/estate/checkout-rehearsal.json).
The preview lists six changes. The deployment applies them and reports
`mode complete`. The second fixture rejects the Wide IP publication, restores
the five earlier writes in reverse order and reports `mode rolled_back`.

```sh
compile_fixture bindings/c/examples/estate/estate.c estate
./estate --preview fixtures/estate/checkout-rehearsal.json
./estate fixtures/estate/checkout-rehearsal.json

jq '. + {reject: .manifest.publication}' fixtures/estate/checkout-rehearsal.json > checkout-refused.json
./estate checkout-refused.json
```

<a id="checkout-release-flow"></a>

<!-- diagram: linked plan-flow -->

![The plan orders the changes. A connected executor needs current evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[Native estate walkthrough](../../../c-family-api/c_estate_example.html) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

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
