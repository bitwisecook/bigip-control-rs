# Extend an estate

[Python estate](index.md) · [Naming and ownership](../../../../../docs/design/naming.md) · [Estate definition](../../../../../docs/design/estate-definition.md)
[`Allocator`](../../../../../python-api/api/bigip_control.extension.Allocator.html#bigip_control.extension.Allocator) · [`EstateTransaction`](../../../../../python-api/api/bigip_control.EstateTransaction.html#bigip_control.EstateTransaction) · [Estate definition](../../../../../docs/design/estate-definition.md)

## Place extension hooks in a checked estate run

An extension supplies a decision or an external resource the estate planner cannot derive, such as an address from an IPAM system. The estate still owns [admission](../../../../../docs/glossary.rst#term-Admission), verification and [recovery](../../../../../docs/glossary.rst#term-Recovery) for the operation.

<a id="extension-diagram"></a>

<!-- diagram: linked control-layers -->

![The host calls an estate or application layer, which sends the checked plan through execution and the adaptor.](../../../../../docs/guides/control-layers.svg)

| Part | How to add it |
| --- | --- |
| A kind of object, such as `acme/vip-pool` | A `custom` line in the definition. `EstateSnapshot.customs` and each unit give it back. |
| A function or a rule for the placement | `EstateDefinition.loads(text, functions=[...])`. The text calls a function by its `__name__`. |
| An allocator, such as an IPAM | `Providers.allocator(object)`. `Adaptor.allocations(name)` gives its reservations. |
| The names of new objects | `names_for_placement(document, placement, authorities, policy)` |

## Preview a custom allocator and placement

Run `python bindings/python/examples/estate/extension.py` from the repository
root to preview a simulated stage. Add `--commit` to update the fixture.

<!-- example: source bindings/python/examples/estate/extension.py -->

[Python API reference](../../../../../python-api/api/bigip_control.extension.Allocator.html)

## Write an allocator

An allocator has a `name`, a `version` and six methods. The data is plain dictionaries.
The types are in `bigip_control.extension`.

The library saves the intent before it calls `reserve`, and gives the ID of the
operation. Save this ID with the reservation. If the reply does not come, the library
calls `inspect` with the same ID. It does not take a different address for one request.

- If your system refuses the request, return the status `refused`.
- If your system has no record of an operation, return the status `unknown`. A request
  can arrive late.
- To say that your system did not get a request, raise `ExtensionError` with
  `delivery="not-sent"`. Only then can the library send the request again.
- After each other exception, the library inspects the operation. It reports only the
  type of the exception, because the text can contain a secret.
- Refuse a change if the epoch in `held` is not the epoch of your record.

Give each method its own time limit. The `timeout` of a call stops the wait, and not the
method. Each method is sync, because the estate transaction has no async form. It can
run on a thread of the library.

A reservation needs a durable journal, so open the providers with `Providers.journal`.

## Use and release an address

`EstateTransaction.use_allocation` binds a reservation to the objects that get its
address. The stage does a check of the reservation in the prepare. It commits the
reservation just before its decision. If that fails, no device changes.

Before you remove the address, disable each virtual server and call `drain`. It needs
zero connections in each row of the statistics. After the change that removes the
address, call `release`. It reads the objects again. `recover` inspects each
reservation without a known result.

## Name the objects

A policy has a `version`, and a `render` method that returns a path, or `None` if no
rule applies. The library refuses a path outside the folder of the placement, and two
components with one path.

Save the list that `names_for_placement` returns, and give it as `bound` to the next
release. A bound name does not change when the policy or an address changes. A
different explicit name is a conflict, because it is a rename.

`adopted` binds a component to an object that is there already. The object keeps its
name. To get ownership of the object, use `Device.adopt`.
