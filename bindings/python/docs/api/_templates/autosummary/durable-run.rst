{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set asynchronous = objname == "AsyncRun" %}
{% set page = "async-run" if asynchronous else "run" %}
.. autoclass:: {{ objname }}

A :term:`Run` represents an admitted operation. It can outlast the wait that
first submitted it. Save its ID so another caller can open the same run
with the same :term:`Journal` and authority configuration.

:ref:`Status and state <{{ page }}-status>` ·
:ref:`Outcome and wait limits <{{ page }}-outcome>` ·
:ref:`Safe stop <{{ page }}-stop>` ·
:ref:`Recovery example <{{ page }}-recovery-example>`

.. py:attribute:: {{ objname }}.id
   :type: str

Reading ``run.id`` is a synchronous property access in both APIs. It needs no
device or journal read.

.. _{{ page }}-status:

Status and state
----------------

{% if asynchronous %}
.. py:method:: {{ objname }}.status() -> RunStatus
   :async:
{% else %}
.. py:method:: {{ objname }}.status() -> RunStatus
{% endif %}

{% if asynchronous %}
Call ``status = await run.status()``.
{% else %}
Call ``status = run.status()``.
{% endif %}
The result is a :class:`RunStatus` from the journal. This reads no BIG-IP
state and does not advance the run. Use :attr:`RunStatus.state` and
:attr:`RunStatus.cause` to decide what to do next.

.. list-table::
   :header-rows: 1

   * - Recorded state
     - Meaning
   * - ``admitted``
     - The operation has been accepted and its result is pending.
   * - ``prepared``
     - The steps before the switch have completed and the run holds its
       locks. Use the prepared handle to commit the switch or stop.
   * - ``in-doubt``
     - An effect might have been applied. Recover the same run using its
       recorded evidence.
   * - ``committed``
     - An attempt of this run committed.
   * - ``satisfied``
     - The desired state was already present independently of this run.
   * - ``not-committed``, ``refused``, ``lost-race``, ``stopped``
     - The run ended without a committed attempt of its own. Inspect the
       specific state and cause before choosing another action.

.. _{{ page }}-outcome:

Outcome and wait limits
-----------------------

{% if asynchronous %}
.. py:method:: {{ objname }}.outcome() -> AsyncOutcome
   :async:
{% else %}
.. py:method:: {{ objname }}.outcome(*, timeout: float | None = None) -> CommitOutcome
{% endif %}

{% if asynchronous %}
Call ``outcome = await run.outcome()`` to continue this run or get its recorded
result. An ``asyncio.timeout()`` or task cancellation ends the caller's wait.
The admitted run continues under the core's deadline. Await
``run.outcome()`` again to rejoin it.
{% else %}
Call ``outcome = run.outcome(timeout=30)`` to continue this run or get its
recorded result. The timeout is a wait limit in seconds. A ``TimeoutError``
has this run in ``error.run``. The admitted run continues under the core's
deadline. Call ``run.outcome()`` again to rejoin it.
{% endif %}

The call can contact BIG-IP to continue or settle an unfinished run. A
prepared run still needs its prepared handle to commit the switch. On
normal return, ``outcome.committed`` is true for ``committed`` and false
for ``satisfied``. An ``InDoubtError`` reports :term:`In doubt`: the
device might have applied an effect. Keep the same run ID and inspect its
status before making another change.

{% if asynchronous %}
.. py:method:: {{ objname }}.temporary_files() -> list[TemporaryFile]
   :async:
{% else %}
.. py:method:: {{ objname }}.temporary_files() -> list[TemporaryFile]
{% endif %}

Gives the temporary files of an AS3 deployment, and says if each one was
removed or left on the device. This reads only the journal. The list is empty
while the run has no result.

.. _{{ page }}-stop:

Safe stop
---------

{% if asynchronous %}
.. py:method:: {{ objname }}.stop() -> RunStatus
   :async:
{% else %}
.. py:method:: {{ objname }}.stop() -> RunStatus
{% endif %}

{% if asynchronous %}
Call ``status = await run.stop()`` to request a safe stop.
{% else %}
Call ``status = run.stop()`` to request a safe stop.
{% endif %}
Inspect the returned :class:`RunStatus` to see whether the run stopped.
Stopping a prepared run can contact the device to release locks and remove
staged copies or drafts. An effect already applied or possibly submitted
is outside what this call can undo. Use the recorded outcome to decide
whether a separate revert is appropriate.

.. _{{ page }}-recovery-example:

.. rst-class:: inline-example

Reopen a run by ID
------------------

.. graphviz:: /diagrams/{{ "durable-run-async" if asynchronous else "durable-run-sync" }}.dot
   :name: {{ page }}-recovery-diagram
   :caption: Find the original run and choose a journal read, outcome or safe stop.
   :alt: A saved ID finds a journalled run. Status reads the record, outcome
         can continue the run, and stop requests a safe disposition.

The example changes one pool member on a
:class:`~bigip_control.transport.fixture.FixtureDevice`. It closes the
original adaptor and reopens the same journal twice. Each adaptor reads
the outcome of the original committed run. The fixture verifies exactly
one commit.

{% if asynchronous %}
Use :meth:`AsyncAdaptor.run` with the saved run ID and await the lookup.
The async adaptor currently exposes lookup by run ID. If you have only
the original request ID, the blocking :meth:`Adaptor.run_for_request`
can resolve it from the same journal outside the event-loop thread.
{% else %}
Use :meth:`Adaptor.run` with the saved run ID, or
:meth:`Adaptor.run_for_request` with the original :term:`Request ID`.
Both load an existing entry from the journal.
{% endif %}

Run the :download:`full fixture script </examples/durable_run.py>` with
the installed Python binding.

.. code-block:: shell

   python3 bindings/python/examples/adaptor/durable_run.py

.. literalinclude:: /examples/durable_run.py
   :pyobject: {{ "reopen_async" if asynchronous else "reopen_sync" }}
   :name: {{ page }}-recovery-python-example
   :class: linked-api-example
   :caption: Reopen the journal and read the outcome of the same run
   :language: python

.. code-block:: text

   Sync: committed
   Async: committed

Related design and guides
-------------------------

{% if asynchronous %}
* :class:`Run` and :class:`AsyncTransaction`
{% else %}
* :class:`AsyncRun` and :class:`Transaction`
{% endif %}
* :doc:`Glossary </glossary>`
* `Recovering an admitted run <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/async-calls.md#recovering-an-admitted-run>`_
* `Python transaction guide <../../bindings/python/docs/adaptor.html#admit-the-change-and-wait-for-its-outcome>`_
