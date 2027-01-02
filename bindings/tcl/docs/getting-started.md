# Get started with BIG-IP in Tcl

[Tcl manual](index.md) · [TclOO API](../../../tcl-api/index.html) ·
[Architecture](../../../docs/design/layers.md#the-adaptor)

Use the native Tcl package to inspect a saved listener, resolve an uncertain
commit and rehearse a checkout rollout. The examples use saved files and
memory fixtures. They need no BIG-IP address or credentials.

## Set up the installed Tcl package

Install Tcllib and the BIG-IP Tcl package for your interpreter. Use Tcl 8.6,
9.0 or 9.1 with the native library and Tcl sources from the same SDK release.
The commands use `tclsh`, so choose the matching executable. Run from the
source tree or the unpacked Tcl manual. Enter the absolute path to the folder
that contains `pkgIndex.tcl`:

```sh
export BIGIP_TCL_PACKAGE_DIR=/path/to/bigip-binding
export TCLLIBPATH="$BIGIP_TCL_PACKAGE_DIR${TCLLIBPATH:+ $TCLLIBPATH}"
```

If a typed load reports an unexpected argument count or an unknown native
operation, install the Tcl sources and native extension from the same package.

[Build and install the Tcl package](../../../docs/build-bindings.md#build-the-native-tcl-package)

## Read a saved listener and TLS association

Run the [archive script](../examples/adaptor/archive.tcl) with the
[saved SCF](../../../fixtures/archive-objects.scf). It loads the listener
and follows its default pool. The first two lines give its destination and
pool. The remaining lines show saved monitors, rules and DNS objects.

```sh
tclsh bindings/tcl/examples/adaptor/archive.tcl scf fixtures/archive-objects.scf
```

```text
2001:db8::10%0.443
/Tenant/App/backend
```

A [saved observation](../../../docs/glossary.rst#term-Observation) shows the
configuration captured in the file. The view supplies the loaded pool and
other objects without reopening the archive.

<a id="tcl-start-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A connected transaction uses starting evidence to compute a separate draft and preview.](../../../docs/guides/observation-flow.svg)

Run the [certificate path script](../examples/adaptor/certificate_path.tcl)
with the [saved UCS](../../../fixtures/tls-path/backup.ucs) to follow the
client SSL profile to its certificate and key. The script compares the
pair and prints its status:

```sh
tclsh bindings/tcl/examples/adaptor/certificate_path.tcl fixtures/tls-path/backup.ucs /Shop/checkout
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[ArchiveDriver](../../../tcl-api/ArchiveDriver.html) ·
[Device load](../../../tcl-api/Device.html#load) ·
[View find](../../../tcl-api/View.html#find)

## Resolve an uncertain pool change

Run the [complete recovery script](../examples/adaptor/recover_reply.tcl).
It changes one fixture pool member from ratio 2 to 5. The fixture accepts the
commit and drops the reply. The script then resolves the original run ID.

```sh
tclsh bindings/tcl/examples/adaptor/recover_reply.tcl
```

```text
Commit reply: maybe-delivered
Recovered: committed
Commit requests: 1
```

<a id="tcl-start-same-run"></a>

<!-- example-links: tcl-getting-started-run -->

```tcl
set active_run [$adaptor run $run_id]
set result [$active_run outcome]
puts [$result committed]
```

Use the `run_id` from the error fields. `outcome` waits for the result of
that run. The excerpt prints `1` when the resolved result is committed.
The complete script checks that the fixture received one commit.

[Run outcome](../../../tcl-api/Run.html#outcome) ·
[Error and recovery examples](errors.md) ·
[Continue after a timed-out wait](errors.md#handle-a-stopped-wait) ·
[Execution timeline](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/https_listener.tcl) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
tclsh bindings/tcl/examples/adaptor/https_listener.tcl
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

The [checkout program](../examples/estate/estate.tcl) defines a small checkout
manifest with an LTM writer and a DNS writer in memory. Start with both
writers empty. Run both outcomes:

```sh
tclsh bindings/tcl/examples/estate/estate.tcl fixture
tclsh bindings/tcl/examples/estate/estate.tcl fixture-rollback
```

`fixture` prints `mode complete, pending 0` and five successful writes. In
`fixture-rollback`, the Wide IP write is refused. The report starts with
`mode rolled_back, pending 0` and lists the earlier four changes in reverse:

```text
apply dns /Common/checkout.example.net 0
restore dns /Common/checkout-a 1
restore dns /Common/checkout-east 1
restore east /Common/checkout 1
restore east /Common/checkout-backend 1
```

<a id="tcl-start-estate-plan"></a>

<!-- diagram: linked plan-flow -->

![The plan orders changes by their dependencies. Connected execution needs evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[Estate deploy](../../../tcl-api/Estate.html#deploy) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

## Evidence for the connected workflows

| Connected goal | Current Tcl exercise and API | Remaining live evidence |
| --- | --- | --- |
| Custom TLS and HTTPS listener | The UCS exercise reads the saved client SSL association. The checked recovery fixture changes a pool member. The Tcl `Device` API has no checked certificate and key file installation or removal operation. | Use a qualified native path to install the protected pair, attach it to the client SSL profile and virtual server, and observe HTTPS. Verify the update and ordered removal of listener, profile and unreferenced assets. Capture client, Configuration utility and exported SCF evidence from the same run. |
| Grouped LTM and BIG-IP DNS | The fixture checks order and restoration in memory. `Estate preview_with_drivers` can observe connected participants for a preview. The Tcl `Estate` API exposes no connected ConfigSync or grouped execution. | Verify the explicit writer, peer convergence to its revision, and the expected serving state. Then verify GTM publication and its answer. Capture the inverse or retirement after a refusal. |

[Connected estate contracts](../../../docs/design/layers.md#estate-transactions) ·
[Acceptance evidence](../../../docs/design/acceptance-evidence.md)
