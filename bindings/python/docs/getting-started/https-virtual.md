# Create an HTTPS virtual server with the Python adaptor

Use the [adaptor](../../../../docs/glossary.rst#term-Adaptor) to manage one
authority. This walkthrough creates a pool, a Client SSL profile and an HTTPS
virtual server in memory. It changes the pool description and removes the three
objects. Install the Python package and run the complete script from the
repository root.

<a id="https-object-flow"></a>

<!-- diagram: linked getting-started-https -->

![The virtual server references a Client SSL profile and a pool. The profile inherits the certificate and key from its parent.](../../../../docs/guides/getting-started-https.svg)

## Create the pool, profile and listener

The [complete script](../../examples/getting_started/https_virtual.py) opens an
adaptor with a [fixture](../../../../docs/glossary.rst#term-Fixture) exchange.
The transaction uses catalogue field names. In particular, `default-pool`
is the Python transaction field for the device's `pool` property.

<a id="https-create-example"></a>

<!-- example-links: getting-started-https -->

```python
create = device.transaction("create-https")
create.add(pool, {"description": "checkout"})
create.add(profile, {"defaults-from": "/Common/clientssl"})
create.add(listener, {
    "destination": "/Common/192.0.2.10:443",
    "ip-protocol": "tcp",
    "default-pool": POOL,
    "profiles": [PROFILE],
})
create.load()
preview = create.preview().as_dict()
assert not preview["blockers"]
assert create.commit().committed
```

[Device transaction](../../../../python-api/api/bigip_control.Device.html#bigip_control.Device.transaction) ·
[Transaction](../../../../python-api/api/bigip_control.Transaction.html#bigip_control.Transaction) ·
[Checked change design](../../../../docs/design/layers.md#virtual-transactions)

Load the virtual server again. Check port 443, the Client SSL attachment and
the default pool. Use a second transaction to change the pool description.
To clean up, delete the virtual server before deleting its pool and profile.
Load each name to confirm absence. The script also checks that the unrelated
fixture pool remains.

## Run and check the result

<a id="https-complete-script"></a>

```bash
python bindings/python/examples/getting_started/https_virtual.py
```

```text
Created /Common/start-https on port 443 with /Common/start-tls
Updated /Common/start-pool: checkout ready
Removed listener, pool and profile; unrelated pool remains
```

## Inspect the configuration as SCF

<a id="https-scf-configuration"></a>

[Download the fixture configuration](../../../../fixtures/getting-started/python-https-virtual.scf).
This excerpt records the values after creation. The fixture adds the TCP
profile and the Client SSL profile inherits from `/Common/clientssl`.

```tcl
ltm pool /Common/start-pool {
    description checkout
}
ltm profile client-ssl /Common/start-tls {
    defaults-from /Common/clientssl
}
ltm virtual /Common/start-https {
    destination /Common/192.0.2.10:443
    ip-protocol tcp
    pool /Common/start-pool
    profiles {
        /Common/start-tls { }
        /Common/tcp { }
    }
}
```

## Check the TLS assets and capture a serving listener

The script checks configuration and cleanup. The pool is empty, the fixture
has no TLS handshake, and the fixture profile uses inherited assets.
The fixture rejects reads of `sys/file/ssl-cert` and `sys/file/ssl-key` with
`bigip.rest.400`. A separate [file lifecycle fixture](../../../../crates/control/tests/file_objects.rs)
covers checked file operations in Rust. See the [certificate path example](../adaptor.md#typed-classes-for-each-kind)
for reading a certificate and matching key from an archive.

For a connected demo, use an approved non-serving scope. Prepare a demo
origin, a certificate trusted by the demo browser, and its matching key.
Check the account and driver can qualify each required change and its cleanup.
Use a certificate for the demo DNS name. Keep the key and any passphrase out
of the configuration excerpt and captures.

<a id="https-device-capture"></a>

**Device capture.** In the BIG-IP web UI, show the virtual server destination,
pool members and attached Client SSL profile. Show the certificate identity
without private key material.

<a id="https-client-capture"></a>

**Client capture.** In a browser, open the demo page through the listener's
HTTPS name. Show the full demo address and an identifiable response from the
demo origin. Record the observed configuration and script revision with the
captures. These captures require a live demo reservation.
