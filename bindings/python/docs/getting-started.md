# Getting Started with Python

Install the Python binding before you run the examples. Run the commands
from the root of the unpacked Python manual or a source checkout. These
exercises use saved configurations and in-memory fixtures. They do not need
device access or credentials.

[Python manual](index.md) · [API reference](../../../python-api/index.html) ·
[Errors and recovery](errors.md) · [Glossary](../../../docs/glossary.rst)

## Read a listener and check its TLS reference

<a id="python-start-read-flow"></a>

<!-- diagram: linked control-layers -->

![The adaptor reads saved or native evidence and returns a typed view.](../../../docs/guides/control-layers.svg)

This saved SCF contains a virtual server and its backend pool. The listener
names the pool it forwards to. Pass the file to the adaptor through an
archive driver to inspect the configuration.

<a id="python-start-listener-scf"></a>

<!-- example: source fixtures/checkout.scf -->

The [saved TLS exercise](../examples/adaptor/certificate_path.py) uses a
separate UCS fixture. It follows the virtual server's client SSL profile,
certificate and key. Its match result describes the saved pair.

```sh
python3 bindings/python/examples/adaptor/certificate_path.py fixtures/tls-path/backup.ucs /Shop/checkout
```

Look for `the pair matches`. The output identifies the profile and files
without printing their contents.

## Change and restore a pool member

The [complete fixture program](../examples/adaptor/outcome_and_revert.py)
starts with a pool member ratio of 2. Run it to compare an already-satisfied
request, a committed change and the checked inverse. It runs both the
blocking and async Python APIs against separate fixtures.

```sh
python3 bindings/python/examples/adaptor/outcome_and_revert.py
```

```text
Sync: satisfied, committed, reverted; ratio 2
Async: satisfied, committed, reverted; ratio 2
```

<a id="python-start-pool-change"></a>

In the blocking example, `change()` builds a draft with the requested ratio.
`commit()` qualifies and runs the change. The
[`CommitOutcome`](../../../python-api/api/bigip_control.CommitOutcome.html)
gives the original run and the method that prepares its inverse.

<!-- example-links: python-start-checked-change -->

```python
forward = change(device, "sync-forward", 6).commit()
assert forward.committed
reverse = forward.revert()
assert reverse.committed
```

Use a new loaded view to check current state. An existing view retains the
earlier evidence. After an interrupted wait, reopen the recorded run and
read its outcome before you submit another change.

## Create, change and remove an HTTPS virtual server

<a id="python-start-https-listener"></a>

The [complete HTTPS program](../examples/adaptor/https_listener.py) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
python3 bindings/python/examples/adaptor/https_listener.py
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
private key, and no client connects to the virtual server. For a live
service, install the pair, attach it to the profile, and test the service
from the client network.

[Managed adaptor](adaptor.md) · [Checked execution](../../../docs/design/execution-timelines.md)

## Rehearse an application across LTM and DNS

<a id="python-start-estate-flow"></a>

<!-- diagram: linked execution-flow -->

![The executor records admission, then uses a driver and transport for checked changes.](../../../docs/guides/execution-flow.svg)

Run the [complete typed estate program](../examples/estate/typed_deploy.py).
The fixture has one LTM authority and one DNS authority. It checks the
ordering, checks that incomplete evidence blocks all writes, and restores
the original state after a rehearsal.

```sh
python3 bindings/python/examples/estate/typed_deploy.py --explain
```

```text
Preview: 5 ordered changes; last gtm/wideip/a
Deploy: complete; 5 writes
Blocked: 5 missing observations; zero writes
Rollback: 5 reverse writes; 0 pending
```

Use the [checkout deployment design](../../../docs/design/checkout-workload.md#add-an-ha-pair)
to extend the configuration to an HA LTM pair. Give the LTM writer and
receiver separate management endpoints. Keep DNS outside the sync domain.
Check LTM peer convergence and serving readiness before DNS publication.
The fixture above tests the plan and its inverse. Live HA and client
results require independent readback from the participating devices.

[Estate guide](estate-deployment.md) ·
[Estate definition](../../../docs/design/estate-definition.md) ·
[Execution recovery](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)
