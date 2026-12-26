{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

An ``ObservedObject`` pairs the identity of one BIG-IP object with what a read
established about it. An estate :term:`manifest` says what should exist. An
``ObservedObject`` gives the :term:`preview` evidence to compare with that
desired configuration.

:ref:`Fields <observed-object-fields>` ·
:ref:`Where it fits <observed-object-context>` ·
:ref:`Is this live? <observed-object-live>` ·
:ref:`Pool example <observed-object-pool-example>` ·
:ref:`Design and guides <observed-object-guides>`

.. _observed-object-fields:

Fields
------

.. autoclass:: {{ objname }}
   :members: id, observation
   :member-order: bysource

.. _observed-object-context:

Where it fits
-------------

An :class:`~bigip_control.model.ObjectId` names the :term:`authority`, kind and
name. That distinction matters because two systems can each have a pool named
``/Common/checkout-backend``. An :class:`Observation` describes what was known
about the specific pool.

The collection of starting observations is the :term:`baseline`.
A :class:`FixtureBackend` is a :term:`backend` that keeps the example
configuration in memory. It gives the deployment something to read and change.
It can also refuse a step, so you can see what the deployment would undo.
Running that procedure against the simulated target is a :term:`rehearsal`.

.. graphviz:: /diagrams/estate-observation.dot
   :name: observed-object-baseline-diagram
   :caption: How the estate preview uses an observed object. Select a box to open its definition.
   :alt: The object identity and read result form a baseline record. The
         preview compares it with the requested configuration and proposes a step.

.. _observed-object-live:

Is this live?
-------------

An :term:`observation` is a record of what one read established at the time.
In the example below, the records come from a :term:`fixture`, a prepared
example with invented starting data. An ``ObservedObject`` does not contact a
device, keep itself current, or store a read timestamp. It can carry a
:term:`revision` from the source. A revision identifies a version even when
it does not tell you when the read happened.

If you need a fresh preview from devices, use :meth:`Estate.preview` with a
driver for each authority. It reads through those drivers and returns a plan
and any read problems. The standalone :func:`preview` used here compares the
manifest against the records you pass in, with no network connection.

.. _observed-object-pool-example:

Preview and rehearse a backend pool
-----------------------------------

The manifest asks BIG-IP to create a :term:`backend pool` for the checkout
servers. The fixture backend simulates the system that manages the pool.
Compare these two starting observations:

* :attr:`~ObservationState.VERSIONED_ABSENT` means the pool is known to be
  absent at a particular revision. The preview can propose creating it.
* :attr:`~ObservationState.UNKNOWN` means the evidence does not establish
  whether the pool exists. The preview blocks the step.

A preview only proposes a step. A :term:`state transition` happens when the
rehearsal applies it. On success, the pool becomes present in memory. If the
later DNS publication fails, :term:`rollback` removes the newly created pool
so its final observation again reports absence. Compare the starting record
with the one in :attr:`RehearsalResult.observed`.

.. graphviz:: /diagrams/estate-pool-rehearsal.dot
   :name: observed-object-rehearsal-diagram
   :caption: How the pool state changes during a rehearsal
   :alt: The simulated pool starts absent and becomes present when created.
         If the later DNS step refuses, rollback removes the pool.

Install the Python package and run the complete example from the
repository root. Select an underlined API name in the code to open its
definition.

.. code-block:: shell

   python3 bindings/python/examples/estate/observed_object.py

.. literalinclude:: /examples/observed_object.py
   :name: observed-object-python-example
   :caption: Compare pool observations and run two rehearsals
   :language: python

.. code-block:: text
   :name: observed-object-example-output
   :caption: Output from the preview and rehearsal

   versioned_absent -> create
   unknown -> blocked
   complete -> present
   rolled_back -> versioned_absent

.. _observed-object-guides:

Related design and guides
-------------------------

* :doc:`Glossary </glossary>`
* `Architecture and layer boundaries <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#layers>`_
* `Estate transaction design <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#estate-transactions>`_
* `Python manual for estate preview and deployment <../../bindings/python/docs/estate-deployment.html>`_
* :ref:`estate-rehearse-failed-dns` in the native Python reference.
