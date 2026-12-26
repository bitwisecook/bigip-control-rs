# Deploy an application stage with Python estate and GTM

Use an [estate](../../../../docs/glossary.rst#term-Estate) when a release
has more than one authority. This walkthrough changes the idle LTM cohort,
switches GTM to that cohort and restores the baseline. Install the Python
package and run the complete script from the repository root.

<a id="estate-topology"></a>

<!-- diagram: linked getting-started-estate -->

![The estate prepares the LTM pair and verifies readiness before GTM publishes the new cohort.](../../../../docs/guides/getting-started-estate.svg)

## Prepare the LTM stage, then publish

The [complete script](../../examples/getting_started/estate_release.py)
supplies two independent simulated LTM devices and one simulated GTM device.
It sets up blue and green listeners and an A wide IP. The LTM transaction
changes a member ratio from 2 to 6. The [serving path](../../../../docs/glossary.rst#term-Serving-path)
associates the listeners with the blue and green GTM pools.

<a id="estate-stage-example"></a>

<!-- example-links: getting-started-estate -->

```python
estate = Estate(adaptor, serving=[path])
stage = estate.transaction("checkout", Stage("promote-green", list(PEERS)))
stage.edit_each(lambda _, draft: draft.set(pool(POOL), ["members", MEMBER, "ratio"], 6))
plan = stage.cohorts()[0]
assert (plan.live.pool, plan.idle.pool) == (BLUE, GREEN)
assert all(not item.blockers for item in stage.preview().values())
prepared = stage.prepare()
results = prepared.commit()
```

The script verifies that blue still serves after preparation. Commit verifies
the LTM changes and switches GTM to green. To clean up, revert the GTM outcome
first. Then revert the LTM outcomes and check the starting ratios again.

[Estate transaction](../../../../python-api/api/bigip_control.EstateTransaction.html#bigip_control.EstateTransaction) ·
[Serving path](../../../../docs/design/layers.md#the-traffic-commit-point) ·
[Estate design](../../../../docs/design/layers.md#estate-transactions)

## Run and check the result

<a id="estate-complete-script"></a>

```bash
python bindings/python/examples/getting_started/estate_release.py
```

```text
Prepared LTM stage; GTM still selects blue
Committed LTM stage; GTM selects green
Restored blue publication and both starting member ratios
```

## Inspect the starting configuration

<a id="estate-scf-configuration"></a>

[Download the sanitised SCF excerpt](../../../../fixtures/getting-started/python-estate-release.scf).
The excerpt shows the member change and the initial GTM selection. The fixture
seeds listener readiness and DNS objects separately.

```tcl
ltm pool /P/checkout {
    members {
        /P/web1:8443 { ratio 2 }
    }
}
gtm pool a /P/shop_blue {
    enabled
    load-balancing-mode round-robin
}
gtm pool a /P/shop_green {
    disabled
    load-balancing-mode round-robin
}
gtm wideip a /P/shop.example {
    pool-lb-mode global-availability
    pools {
        /P/shop_blue { order 0 }
        /P/shop_green { order 1 }
    }
}
```

## Check an HA pair before connecting it

The Python fixture demonstrates the estate ordering and GTM switch. The two
LTM fixtures have no ConfigSync group or shared revision. A direct
`config_sync_group()` read with the Python fixture returns
`bigip.connection.carrier`. The [Rust grouped fixture](../../../../crates/control/tests/traffic.rs)
uses a separate peer carrier to test ConfigSync before GTM publication.

For an approved connected run, supply pinned management connections for both
LTM peers and the GTM writer. Read each peer's group with
`Device.config_sync_group()`. Verify the group, roles, serving state and the
same baseline revision. Use a durable journal. Bind the designated writer and
the reviewed evidence with `EstateTransaction.sync_group()` before
qualification. Check the forward and inverse routes, convergence, serving
readiness and expected receiving save. Keep GTM publication on the old cohort
until those checks pass. Use the [ConfigSync contract](../../../../docs/design/layers.md#sync-groups)
and the [recovery matrix](../../../../docs/design/estate-recovery-matrix.md)
if a peer's state or a delivery result is uncertain.

<a id="estate-device-capture"></a>

**Device capture.** Show the active and standby roles and the synchronised
group in the BIG-IP web UI. Capture the LTM listener and pool on both peers.
Show the GTM wide IP and the selected cohort after publication.

<a id="estate-client-capture"></a>

**Client capture.** Open the estate demo DNS name in a browser that uses the
approved demo resolver. Show the matching URL and a response that identifies the
active demo revision. Record the tested group, device versions and script
revision with the capture. These captures require a live demo reservation.
