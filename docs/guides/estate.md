# Estate orchestration

![Wide IP publication links to a DNS member and the LTM listener, pool and origin.](estate-topology.svg)

[Stack manual](README.md) · [Estate API](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/index.html)

Estate coordinates changes across configuration authorities. A planned serving
path can include pool members and an LTM listener. Then it can include a DNS
server virtual, a DNS pool and a wide IP. Each authority identifies a
configuration domain and one designated writer. If two devices have objects
with the same names, declare the authority of each device before they share a
plan.

Use the [estate definition](../design/estate-definition.md#small-and-large-estates) to declare devices and groups. Follow [checkout placement](../design/checkout-workload.md#estate-placement) to map an application role to its authority and writer, including an HA pair.

## Identify the writer that owns each step

Match the manifest's object authority to its writer. Acquire evidence for the [dependencies](../glossary.rst#term-Dependency). Check readiness and the final publication step. Use a retained run ID to resume an interrupted write.

<a id="guide-estate-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The journal records the plan's admission. A scoped worker sends and verifies its operation. Recovery reopens the same run.](execution-flow.svg)

[Execution contract](../design/execution-contracts.md) · [Python estate workflows](../../bindings/python/docs/reference/estate/index.md) · [Diagram source](execution-flow.dot)

<a id="guide-estate-flow-example"></a>

Run the Python fixture with the binding installed. The unknown pool observation blocks the preview. The fixture that refuses publication restores the pool to versioned absence.

```bash
python bindings/python/examples/estate/observed_object.py
```

## Build and inspect a plan

1. Declare the application, the revision, the authorities and their writers,
   and the sites. Also declare the publication object, the desired objects and
   their dependencies.
2. Build a `Plan`. It examines the supported topology, the authority
   ownership, the object identity, the dependencies and the order.
   Dependencies come before the objects that use them. Publication comes after
   its serving paths.
3. Supply observations from fixtures or qualified readers.
   `Plan::preview_readers` keeps the errors of each object. `Plan::preview`
   returns an action for each object: create, update, already satisfied or
   blocked. A blocked action contains its reason. A preview is declarative, and
   it omits sensitive deployed and desired configuration values.
4. For execution, call `VirtualTransaction::check`. It examines every forward
   and inverse operation with the designated writer before a write or a
   checkpoint. Archive snapshots can give information to a plan, but they
   cannot qualify a live write.

```sh
f5-query estate-plan fixtures/estate/checkout-estate.json
```

The [checkout estate fixture](../../fixtures/estate/checkout-estate.json)
shows how the east listener and the DNS publication refer to the objects that
they depend on.

## Virtual transaction and compensation

A virtual transaction covers more than one authority. A native commit applies
only to the writer and the service that run it. The coordinator does these
steps:

1. It does a preflight of the full plan.
2. It writes a checkpoint of the intent.
3. It submits the change locally.
4. It makes sure that the changed object and the serving path are ready before
   it continues.

A local receipt covers one submission. It cannot make the full plan atomic
across devices.

After a failure, the coordinator reconciles the unresolved submissions. Then
it compensates the applied steps in reverse dependency order. For example, if
a wide IP is refused after verified LTM changes, the LTM inverse operations
start. If a client-facing step can still serve traffic, the coordinator
protects its dependencies while independent paths recover.

An error carries the original cause and the pending objects. Each pending
object has an ID and the reason that its rollback did not finish. If the pending
list is not empty, recovery work remains. A completed rollback and a successful
forward deployment are different journal states. From a reconciled checkpoint
of the same application, you can roll forward to a corrected revision. That
revision must have a different revision ID.

## Journal and workers

| API | Responsibility |
| --- | --- |
| `Backend` | All operations for one authority: observation, qualification, submission, verification, verification of the restored state, and confirmation of the drain. |
| `Router` | Bind workers by authority and refuse a changed writer configuration. |
| `JournalStore` | Store the exact intent and the checkpoint changes with exclusive coordination rights. If the storage fails, no more writes occur. |
| `DurableJournal` | The Unix implementation in `bigip_control::journal`. It atomically stores encrypted checkpoints and authority claims in a directory that the caller owns. The caller supplies a 32-byte key. Recovery after a restart must use the same plan, key and durable store. |

Treat before-images and checkpoints as configuration secrets. Keep the
configuration save and the HA sync as separate authority operations, because
they can store or send unrelated pending changes.

These operations are not qualified: failover of a group writer, Advanced WAF apply
for a specific service, and GTM sync.
[Execution and ownership contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-orchestration-execution.md#recovery-and-ownership)
·
[Estate design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-estate-operations.md#apply-roll-forward-and-roll-back)

## Retirement

Retirement uses a complete, fresh inventory with directed references, active
roots, retention and drain status. A preview marks the objects that are
reachable or protected, and finds the owned candidates for deletion. Before a
sweep schedules each delete, it examines the ownership, the references and the
initial state again.

Keep dependencies that are shared, borrowed or unresolved until their owners
and readers are settled.
[Retirement reference](https://bitwisecook.github.io/bigip-control-rs/rustdoc/bigip_control/estate/struct.Retirement.html)
·
[Retire unused objects](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-estate-operations.md#retire-unused-objects)

## IPAM and authentication providers

Use `provider` to show where an external service is hosted and which parts of
the estate use it. Use a device, group or role name in `-on` and `-used-by`.
Use `-site` or `-endpoint` for a service outside the managed device inventory.

```tcl
# The estate has one site, with two edge devices and a directory.
estate shops
site east
device edge-a -site east
device edge-b -site east
device directory-a -site east -kind identity
group edge -members {edge-a edge-b}

# Each provider has a kind, a place and the groups that use it.
provider addresses -kind ipam -site east -endpoint ipam.example.test -used-by {edge}
provider directory -kind active-directory -on {directory-a} -used-by {edge}
provider sign-in -kind oidc -endpoint https://login.example.test -used-by {edge}
```

Other provider kinds include OAuth, SAML, LDAP, RADIUS, TACACS and Kerberos.
The snapshot checks site and device references. The declarations describe
dependencies. They do not allocate addresses, configure a provider or
authenticate a request. Keep credentials and client secrets in your configured
secret provider.
