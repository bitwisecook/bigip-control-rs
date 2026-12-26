Glossary
========

.. glossary::
   :sorted:

   Authority
      The named system responsible for a set of objects. An object ID includes
      the authority so that two systems can each have an object with the same
      name.

   Backend
      The part of an operation that reads and applies changes to its target.
      A fixture backend keeps the target's objects in memory and can simulate
      failures. It does not connect to a BIG-IP.

   Backend pool
      The group of servers that receives application traffic from a BIG-IP
      listener. In the example, these servers run the checkout application.

   Baseline
      The set of observations used as the starting evidence for a preview or
      change. It may describe an actual read or the invented starting state
      of a fixture.

   Estate
      The named systems that work together to serve an application, together
      with their roles and dependencies. For example, an LTM system serves
      traffic and an authoritative DNS system publishes how to reach it.

   Fixture
      Test setup or data, in the usual programming sense. Here the checkout
      fixture is a JSON file with a manifest and starting observations. The
      framework's fixture backend is the in-memory test double that runs
      the deployment against that data.

   In doubt
      The journal records that a change might have taken effect, but the
      core cannot verify its outcome. Inspect or recover the same run before
      submitting a fresh change.

   Journal
      The store that records an admitted operation, its attempts and their
      outcomes. A durable journal lets another process reopen a run using
      its saved ID and the same authority configuration.

   Manifest
      The description of the desired estate. It says which systems and
      objects are involved, what should exist, and which objects depend on
      others.

   Observation
      A record of what one read established about an object. It can say that
      the object was present, that it was absent, or that the read could not
      tell. A fixture can supply the same kind of record without a live read.
      The record does not refresh on its own. In Python, ``ABSENT`` is a
      definite absence without a recorded revision. ``VERSIONED_ABSENT``
      includes a revision. ``PRESENT`` records existence and ``UNKNOWN``
      records insufficient evidence.

   Preview
      A comparison of the desired configuration with the starting evidence.
      It reports proposed changes or blockers without applying them.

   Rehearsal
      A run of the deployment procedure against a fixture backend. This
      exercises applying changes, verifying them, and undoing them when
      necessary. Any simulated changes stay in memory.

   Request ID
      A caller-supplied identifier for one intended transaction. It ties
      repeated submission of that request to the same admitted run.

   Revision
      An identifier supplied by a source to distinguish versions of the
      object or its absence. It is not necessarily a date, time, or count.

   Rollback
      The work of undoing changes that were applied during an operation so
      that the target returns to its prior configuration. A rehearsal can
      show which changes were restored and which still need attention.

   Run
      An admitted operation recorded in the journal. Its handle or ID lets a
      caller inspect its status or wait for an outcome after leaving the
      original wait.

   State transition
      A change from one state to another. In the pool rehearsal, creating the
      simulated pool changes its state from absent to present. If a later
      step fails, rollback removes the pool and it becomes absent again.
