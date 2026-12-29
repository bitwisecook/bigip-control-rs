{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set entry = generated_edits[fullname] %}
:doc:`Python API reference </index>` / :doc:`{{ entry.module }} <{{ entry.index }}>` / ``{{ objname }}``

Use ``{{ entry.name }}`` to hold proposed settings for ``{{ entry.kind }}``.
Pass the object key to
:meth:`Transaction.edit <bigip_control.Transaction.edit>` to obtain the
typed draft.

.. autoclass:: {{ objname }}
   :members:
   :undoc-members:
   :member-order: bysource

System context
--------------

.. graphviz:: /diagrams/{{ entry.diagram }}.dot
   :name: {{ entry.diagram }}-diagram
   :caption: Change a local {{ entry.name }} draft before a separate commit.
   :alt: Transaction.edit supplies the draft. The setter records a proposed value and the clear method requests the default. Commit is a separate checked operation.

{{ ("Set or clear ``" ~ entry.property ~ "``") | escape | underline }}

Assign ``{{ entry.property }}`` to record a proposed value.
Call ``{{ entry['clear'] }}()`` to request the field's default. Both
operations change the draft in memory. A separate
:meth:`Transaction.commit <bigip_control.Transaction.commit>` can
send changes only after qualification. A stale baseline or missing
capability can refuse the transaction. An admitted :term:`Run` can
continue after the caller stops waiting.

.. rst-class:: inline-example

Worked example
--------------

Given a device and an open transaction, record one value and then request
the default on the same draft.

.. code-block:: python
   :name: {{ entry.diagram }}-python-example
   :class: linked-api-example

   from {{ entry.module }} import {{ entry.name }}

   draft: {{ entry.name }} = tx.edit(device.key("{{ entry.kind }}", "{{ entry.path }}"))
   draft.{{ entry.property }} = {{ entry.literal }}
   draft.{{ entry['clear'] }}()

Run the :download:`complete example </examples/catalogue_edit.py>` against
the in-memory fixture. It changes the draft and checks that the exchange
received no requests.

.. code-block:: shell

   {{ entry.command }}

.. code-block:: text

   {{ entry.expected }}

Next use
--------

* :meth:`Review the local plan <bigip_control.Transaction.preview>`
* :meth:`Commit a checked draft <bigip_control.Transaction.commit>`
* `Use a Python transaction <../../bindings/python/docs/adaptor.html#admit-the-change-and-wait-for-its-outcome>`_
* `See the draft design <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#drafts>`_
* :doc:`Glossary </glossary>`
