{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

An :class:`AsyncTransaction` holds the changes for one authority. Edit its
local draft synchronously. Await calls that read the device, submit a change,
or wait for a result. Use :class:`Transaction` when the caller uses the
blocking API.

:ref:`Commit and recovery <async-transaction-commit>` ·
:ref:`Cancellation example <async-transaction-commit-example>` ·
:ref:`Methods and properties <async-transaction-members>`

.. _async-transaction-commit:

Commit and recovery
-------------------

.. automethod:: {{ objname }}.commit

Call ``outcome = await tx.commit()`` on a draft with the intended edits and
request ID. It submits the draft and waits for an outcome. If you have already
submitted and saved a run handle, use :meth:`AsyncRun.outcome` to wait on that
run.

.. list-table::
   :header-rows: 1

   * - Point in the call
     - Effect
     - What the caller can do
   * - Before admission
     - Qualification may read the device. If cancellation ends the request
       here, this request has sent no mutation.
     - Inspect the error or cancellation. When admission is uncertain,
       resolve the original request before submitting a fresh one.
   * - After admission
     - The core owns a durable :term:`Run`. Cancelling the await leaves
       execution running under the core's deadline.
     - Read ``tx.run``, retain its ID, and await ``run.outcome()`` again or
       inspect ``run.status()``.
   * - Effect possibly applied
     - A deadline can leave the run :term:`In doubt`, reported as
       :exc:`InDoubtError`.
     - Inspect or recover the original run. An in-doubt result cannot tell
       you that the device stayed unchanged.

.. graphviz:: /diagrams/async-commit.dot
   :name: async-transaction-commit-diagram
   :caption: Commit creates a run and waits for its outcome. Select a step to open its definition.
   :alt: Commit checks and admits a draft. The durable run and the caller's wait
         are separate. A later wait can inspect the same run.

.. _async-transaction-commit-example:

.. rst-class:: inline-example

Cancellation after admission
----------------------------

The example uses a :class:`~bigip_control.transport.fixture.FixtureDevice`
instead of a BIG-IP. The fixture pauses the first write after admission. The
program cancels the waiter, lets the write proceed, and reads the outcome
from the same run. The pool member changes once.

Download the :download:`full example </examples/async_commit.py>`. Run it
with Python 3.11 or later and the installed Python binding.

.. code-block:: shell

   python3 async_commit.py

.. literalinclude:: /examples/async_commit.py
   :name: async-commit-python-example
   :class: linked-api-example
   :caption: Cancel the wait and rejoin the admitted run
   :language: python

.. code-block:: text

   Commit wait cancelled
   Same run: committed

.. _async-transaction-members:

Methods and properties
----------------------

.. autoclass:: {{ objname }}
   :members:
   :exclude-members: commit
   :show-inheritance:
   :undoc-members:
   :member-order: bysource

Related design and guides
-------------------------

* :class:`Transaction` and :class:`AsyncRun`
* :doc:`Glossary </glossary>`
* `Run admission and caller waits <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/async-calls.md#run-admission-and-caller-waits>`_
* `Python transaction guide <../../bindings/python/docs/adaptor.html>`_
