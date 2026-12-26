{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

An ``ObservedObject`` pairs a BIG-IP object's identity with what a read
established about it. The estate planner uses that record to decide which
changes the :term:`manifest` requires and which changes it must block.

:ref:`Fields <observed-object-fields>` ·
:ref:`Call style and I/O <observed-object-call-style>` ·
:ref:`Observation sources and freshness <observed-object-sources>` ·
:ref:`Estate planning and rehearsal <observed-object-context>` ·
:ref:`Checkout pool example <observed-object-pool-example>` ·
:ref:`Related documentation <observed-object-guides>`

.. _observed-object-fields:

Fields
------

.. autoclass:: {{ objname }}
   :members: id, observation
   :member-order: bysource

.. _observed-object-call-style:

Call style and I/O
------------------

.. list-table::
   :header-rows: 1

   * - Operation
     - Call style
     - What it does
   * - ``ObservedObject(id, observation)``
     - Ordinary Python value
     - Pairs the ID and observation. No I/O.
   * - :func:`preview` and :meth:`Estate.deploy` with a :class:`FixtureBackend`
     - :term:`Synchronous call`
     - Read the supplied observations. Deploy changes the simulated
       configuration in memory.
   * - :meth:`Estate.preview` with connected drivers
     - :term:`Synchronous call`
     - Reads from the configured devices and returns a plan.
   * - :meth:`bigip_control.AsyncDevice.load`
     - :term:`Asynchronous call`
     - Use ``await`` to load a device view with :class:`bigip_control.AsyncAdaptor`.

The async device API handles individual device reads in asyncio applications.
The estate calls in this example return directly.

.. _observed-object-sources:

Observation sources and freshness
---------------------------------

An :term:`observation` records what one read established at the time. A live
read describes the device at that read. A read from an archive describes the
saved configuration. A :term:`fixture` supplies known starting data for a
test or example.

The record has no read timestamp and does not refresh on its own. It may
carry a :term:`revision`, which identifies the version the source observed.
For a fresh read from devices, use :meth:`Estate.preview` with a driver for
each :term:`authority`. It returns proposed steps and any read problems.

.. _observed-object-context:

Estate planning and rehearsal
-----------------------------

The planner matches each observation to a desired object by
:class:`~bigip_control.model.ObjectId`. The ID includes the authority, so two
systems can each have a pool named ``/Common/checkout-backend``. The
collection of starting observations is the :term:`baseline`.
The standalone :func:`preview` compares that baseline with the manifest
without connecting to a device.

The JSON :term:`fixture` supplies the manifest and starting observations.
:class:`FixtureBackend` is the in-memory test double that uses those
observations as its starting configuration. Pass it as the target of an
:class:`Estate` and call :meth:`Estate.deploy` to run a :term:`rehearsal`.
Set ``reject`` on the backend to refuse a specific object change and exercise
rollback.

Use :func:`preview` with the observations alone when you only need the
proposed steps. To preview changes against actual devices, supply connected
drivers to :meth:`Estate.preview` instead. A successful rehearsal proves
behaviour for the supplied test data. Live capability and device state need
their own checks.

.. graphviz:: /diagrams/estate-observation.dot
   :name: observed-object-baseline-diagram
   :caption: How the estate preview uses an observed object. Select a box to open its definition.
   :alt: The object identity and read result form a baseline record. The
         preview compares it with the requested configuration and proposes a step.

.. _observed-object-pool-example:

Checkout pool example
---------------------

The manifest asks BIG-IP to create a :term:`backend pool` for the checkout
servers. Both simulated targets start with the same observations. One accepts
the deployment. The other rejects the change that publishes the DNS name.

Preview outcomes
~~~~~~~~~~~~~~~~

* :attr:`~ObservationState.VERSIONED_ABSENT` means the pool is known to be
  absent at a particular revision. The preview can propose creating it.
* :attr:`~ObservationState.UNKNOWN` means the evidence does not establish
  whether the pool exists. The preview blocks the step.

Rehearsal and rollback
~~~~~~~~~~~~~~~~~~~~~~

A :term:`state transition` happens when the rehearsal applies a proposed
step. On success, the pool becomes present in memory. If the later DNS
publication fails, :term:`rollback` removes the newly created pool so its
final observation again reports absence. Compare the starting record with
the one in :attr:`RehearsalResult.observed`.

.. graphviz:: /diagrams/estate-pool-rehearsal.dot
   :name: observed-object-rehearsal-diagram
   :caption: How the pool state changes during a rehearsal
   :alt: The simulated pool starts absent and becomes present when created.
         If the later DNS step refuses, rollback removes the pool.

Run the example
~~~~~~~~~~~~~~~

This **synchronous** example runs entirely in memory. Install the Python
package and run the script from the repository root.
Select an underlined API name in the code to open its definition.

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

Related documentation
---------------------

* :doc:`Glossary </glossary>`
* `Architecture and layer boundaries <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#layers>`_
* `Estate transaction design <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#estate-transactions>`_
* `Python async and sync design <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/async-calls.md#python>`_
* `Python manual for adaptors and cancellation <../../bindings/python/docs/adaptor.html>`_
* `Python manual for estate preview and deployment <../../bindings/python/docs/estate-deployment.html>`_
* :ref:`estate-rehearse-failed-dns` in the native Python reference.
