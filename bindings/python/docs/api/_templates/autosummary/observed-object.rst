{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

An ``ObservedObject`` pairs a BIG-IP object's identity with what a read
established about it. The estate planner uses that record to decide which
changes the :term:`manifest` requires and which changes it must block.

:ref:`Fields <observed-object-fields>` ·
:ref:`Observation sources and freshness <observed-object-sources>` ·
:ref:`Estate planning and rehearsal <observed-object-context>` ·
:ref:`Checkout pool example <observed-object-pool-example>` ·
:ref:`Related documentation <observed-object-guides>`

.. _observed-object-fields:

Fields
------

.. autoclass:: {{ objname }}

.. py:attribute:: ObservedObject.id
   :type: bigip_control.model.ObjectId

   The authority, kind and name of the object in the manifest.

.. py:attribute:: ObservedObject.observation
   :type: Observation

   The evidence available about the object, such as a known state and revision.

Creating an ``ObservedObject`` and reading its fields are local Python operations.

.. _observed-object-sources:

Observation sources and freshness
---------------------------------

An :term:`observation` records what one read established at the time. A live
read describes the device at that read. A read from an archive describes the
saved configuration. A :term:`fixture` supplies known starting data for a
test or example.

The record has no read timestamp and does not refresh on its own. It may
carry a :term:`revision`, which identifies the version the source observed.
For a fresh read from devices, call :meth:`Estate.preview` with a connected
driver for each :term:`authority`. The call waits for those reads and returns
proposed steps and read diagnostics. It leaves device configuration alone.

.. _observed-object-context:

Estate planning and rehearsal
-----------------------------

The planner matches each observation to a desired object by
:class:`~bigip_control.model.ObjectId`. The ID includes the authority, so two
systems can each have a pool named ``/Common/checkout-backend``. The
collection of starting observations is the :term:`baseline`.
Call the standalone :func:`preview` to compare that baseline with the
manifest. It returns a plan without connecting to a device or applying
anything.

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

.. rst-class:: inline-example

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

Call :meth:`Estate.deploy` on the fixture target to exercise the proposed
changes. It returns when the simulation finishes. Applying the pool step
changes its simulated state from absent to present. If the later DNS
publication fails, :term:`rollback` restores the pool to absent. Read
:attr:`RehearsalResult.observed` for the final state and
:attr:`RehearsalResult.mode` for the outcome of the rehearsal.

.. graphviz:: /diagrams/estate-pool-rehearsal.dot
   :name: observed-object-rehearsal-diagram
   :caption: How the pool state changes during a rehearsal
   :alt: The simulated pool starts absent and becomes present when created.
         If the later DNS step refuses, rollback removes the pool.

Run the example
~~~~~~~~~~~~~~~

The example runs entirely in memory. Install the Python binding. Save the
:download:`full example </examples/observed_object.py>` and the
:download:`rehearsal fixture </examples/checkout-rehearsal.json>` in one
directory.
Select an underlined API name in the code to open its definition.

.. code-block:: shell

   python3 observed_object.py checkout-rehearsal.json

.. literalinclude:: /examples/observed_object.py
   :name: observed-object-python-example
   :class: linked-api-example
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
* :meth:`bigip_control.AsyncTransaction.commit` for an awaited device write.
  See the `Python transaction guide <../../bindings/python/docs/adaptor.html>`_
  for admission, cancellation and recovery of a run.
* `Python manual for estate preview and deployment <../../bindings/python/docs/estate-deployment.html>`_
* :ref:`estate-rehearse-failed-dns` in the native Python reference.
