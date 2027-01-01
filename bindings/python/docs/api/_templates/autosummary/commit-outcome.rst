{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set asynchronous = objname == "AsyncOutcome" %}
{% include "autosummary/family-purpose.rst" %}
.. py:class:: {{ objname }}

.. py:attribute:: {{ objname }}.committed
   :type: bool

   True if this run committed a change. False on a returned outcome means
   the requested state was already satisfied.

.. py:attribute:: {{ objname }}.run
   :type: {{ "AsyncRun" if asynchronous else "Run" }}

   The durable run for this outcome. The property is synchronous.

.. py:attribute:: {{ objname }}.attempt
   :type: str | None

   The committed attempt ID when available. A satisfied outcome has no
   committed attempt.

.. py:attribute:: {{ objname }}.audit
   :type: CommitAudit | None

   The recorded :class:`~bigip_control.preview.CommitAudit` when available. It can describe attempted units,
   verified effects and field values before and after the operation.

{% if asynchronous %}
.. py:method:: {{ objname }}.revert() -> AsyncOutcome
   :async:

   Await the call to qualify and run a separate inverse transaction.
   Cancelling this wait leaves that operation running.
{% else %}
.. py:method:: {{ objname }}.revert(*, timeout: float | None = None) -> CommitOutcome

   Call to qualify and run a separate inverse transaction. The timeout
   limits the caller's wait in seconds. A timeout does not attach an
   inverse run handle to the exception.
{% endif %}

The returned outcome carries the inverse run's ID. This outcome still
describes the forward run. A satisfied outcome has no owned effect.
Calling revert on it raises :exc:`~bigip_control.errors.InvalidError`
with ``bigip.revert.not-owned``.

A field that another writer changed can prevent the inverse. A ConfigSync
participant requires a coordinated group revert. If the result is
uncertain, inspect the original journal's recovery information before
starting another change.

.. py:method:: {{ objname }}.accept_irreversible()

   Allow inverse plans with steps that have no inverse. This changes the
   local revert policy.

.. py:method:: {{ objname }}.forbid_irreversible()

   Refuse inverse plans with irreversible steps. This restores the
   default policy.

.. py:method:: {{ objname }}.accept_ordered()

   Allow an inverse that uses ordered groups. The policy method does not
   execute the inverse.

{% include "autosummary/family-context.rst" %}
