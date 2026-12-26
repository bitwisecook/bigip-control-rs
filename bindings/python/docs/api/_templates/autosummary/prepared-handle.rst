{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set asynchronous = objname == "AsyncPrepared" %}
{% include "autosummary/family-purpose.rst" %}
.. py:class:: {{ objname }}

.. py:attribute:: {{ objname }}.run
   :type: {{ "AsyncRun" if asynchronous else "Run" }}

   The durable run. Read this property synchronously and save the run ID
   before starting the switch.

.. py:attribute:: {{ objname }}.preview
   :type: Preview

   The qualified preview retained by this handle. Reading it makes no
   device request.

{% if asynchronous %}
.. py:method:: {{ objname }}.commit() -> AsyncOutcome
   :async:

   Await the call to switch and wait for its outcome. Cancelling the wait
   leaves the admitted work running. Use :meth:`AsyncRun.status` or
   :meth:`AsyncRun.outcome` on the saved run handle.
{% else %}
.. py:method:: {{ objname }}.commit(*, timeout: float | None = None) -> CommitOutcome

   Call to switch and wait for its outcome. A timeout ends the caller's
   wait and leaves the admitted work running. Use :meth:`Run.status` or
   :meth:`Run.outcome` on the saved run handle.
{% endif %}

The switch applies the staged changes and releases the locks for this
transaction. The call consumes the prepared handle. If the device might
have applied an effect and the core cannot verify it, the outcome can raise
``InDoubtError``. Inspect the original run before you start another change.

{% if asynchronous %}
.. py:method:: {{ objname }}.stop() -> RunStatus
   :async:

   Await the call before the switch to stop the preparation.
{% else %}
.. py:method:: {{ objname }}.stop() -> RunStatus

   Call before the switch to stop the preparation.
{% endif %}

The call removes staged copies and drafts and releases the locks. A
preparation can also have applied an in-place change. Stopping does not
reverse that change. Inspect the returned status.

A second call to commit or stop on a consumed handle raises
``ConflictError`` with code ``bigip.prepare.done``.

{% include "autosummary/family-context.rst" %}
