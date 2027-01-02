BIG-IP Python bindings
======================

The Python package gives typed views of BIG-IP objects, estate transactions and
application rollout plans in stages.

.. toctree::
   :maxdepth: 1

   glossary

.. _python-owning-layer-map:

Where a Python call belongs
---------------------------

Start at the layer that owns your operation. Select a node in the diagram
to open its Python reference.

.. graphviz:: /diagrams/python-owning-layers.dot
   :name: python-owning-layers-diagram
   :caption: An estate orders work across authorities. An adaptor selects one device handle.
   :alt: A Python program can plan at the estate or read directly through an adaptor.
         The estate uses the execution journal and adaptor. The adaptor returns a device
         handle that reads observations and sends native operations through a driver
         and transport.

.. list-table::
   :header-rows: 1
   :widths: 23 37 40

   * - Goal
     - Start here
     - What the call owns
   * - Plan an application rollout
     - :func:`bigip_control.application.plan`
     - Calculates blue/green or canary stages from the supplied topology.
       Planning makes no device request.
   * - Coordinate several authorities
     - :class:`bigip_control.Estate` or :class:`bigip_control.estate.Estate`
     - The top-level estate coordinates checked transactions.
       The manifest estate previews placement and rehearses it on a fixture.
   * - Work on one authority
     - :class:`~bigip_control.adaptor.Adaptor` or
       :class:`~bigip_control.adaptor.AsyncAdaptor`
     - Binds each authority to a driver and journal. Selecting a
       :term:`Device handle` makes no device request.
   * - Read evidence or draft a change
     - :class:`~bigip_control.adaptor.Device` or
       :class:`~bigip_control.adaptor.AsyncDevice`
     - Loads a :class:`~bigip_control.adaptor.View` from the source.
       A draft holds intended edits until check and admission.
   * - Continue work after admission
     - :class:`~bigip_control.adaptor.Run` or
       :class:`~bigip_control.adaptor.AsyncRun`
     - Identifies the admitted work in the :term:`Journal`. Use the same
       :term:`Run` to inspect or wait again after a timeout.
   * - Choose native operations or a carrier
     - :class:`~bigip_control.driver.ListDriver`,
       :class:`~bigip_control.driver.CachedDriver`,
       :class:`bigip_control.Connection` or
       :class:`bigip_control.transport.Exchange`
     - The driver handles the protocol or archive format.
       The :term:`Carrier` supplies the exchange or source bytes.

`Adaptor, estate and application walkthrough`_ ·
`Shared layer design <../docs/design/layers.html#the-adaptor>`_ ·
`Python call and wait design <../docs/design/async-calls.html#python>`_

.. _python-native-read-snapshot-example:

Read a saved listener and pool
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Run this example with the path of an SCF and the full path of a virtual server:

.. code-block:: python

   import sys

   from bigip_control import Connection
   from bigip_control.adaptor import Adaptor
   from bigip_control.model import ltm

   # Open the file as a device with the name "east".
   with Adaptor.open({"east": Connection.file(sys.argv[1])}) as adaptor:
       # Read the virtual servers with their default pools.
       view = adaptor.device("east").load(ltm.Virtual, follow=["default_pool"])
       virtual = view.get(ltm.Virtual, sys.argv[2])
       if virtual is not None:
           print(virtual.destination)
           # Follow the link to the pool, and show its members.
           if virtual.default_pool is not None:
               print(virtual.default_pool.name, *virtual.default_pool.members)


The `iRule profiling examples`_ show disassembly with source locations and
instruction counts.

BIG-IP catalogue
----------------

The catalogue gives each available Python call with its BIG-IP route or command,
its parameters and examples.

- `iControl REST routes`_
- `tmsh topics`_
- `Managed object examples`_

`Python Getting Started`_ · `Python management guide`_ · `All language manuals`_

API reference
-------------

Values and offline operations
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.Endpoint
   bigip_control.pool
   bigip_control.Pending
   bigip_control.invoke

Adaptor namespace
~~~~~~~~~~~~~~~~~

Start an estate operation at the estate. For work on one authority,
:class:`~bigip_control.adaptor.Adaptor` returns the
:class:`~bigip_control.adaptor.Device` that owns its reads and drafts.
:class:`~bigip_control.adaptor.AsyncAdaptor` returns an
:class:`~bigip_control.adaptor.AsyncDevice` for asyncio code.

Use :meth:`~bigip_control.adaptor.Device.load` to obtain a view.
:meth:`~bigip_control.adaptor.Device.transaction` creates a draft locally.
A checked :meth:`~bigip_control.adaptor.Transaction.commit` can send changes.
An admitted :class:`~bigip_control.adaptor.Run` retains its outcome when the
caller stops waiting. Use the async transaction and run types when the
program awaits those operations.

.. autosummary::
   :toctree: api
   :template: autosummary/class-alias.rst
   :nosignatures:

   bigip_control.adaptor.Adaptor
   bigip_control.adaptor.Device
   bigip_control.adaptor.AsyncAdaptor
   bigip_control.adaptor.AsyncDevice
   bigip_control.adaptor.Providers
   bigip_control.adaptor.View
   bigip_control.adaptor.Observation
   bigip_control.adaptor.ObjectClassification
   bigip_control.adaptor.FieldState
   bigip_control.adaptor.Key
   bigip_control.adaptor.Pending
   bigip_control.adaptor.SourceDifference
   bigip_control.adaptor.Transaction
   bigip_control.adaptor.Preview
   bigip_control.adaptor.Prepared
   bigip_control.adaptor.Run
   bigip_control.adaptor.RunStatus
   bigip_control.adaptor.CommitOutcome
   bigip_control.adaptor.AsyncTransaction
   bigip_control.adaptor.AsyncPrepared
   bigip_control.adaptor.AsyncRun
   bigip_control.adaptor.AsyncOutcome

Adaptor and drivers
~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.Adaptor
   bigip_control.Device
   bigip_control.DeviceIdentity
   bigip_control.PresentCopy
   bigip_control.Claim
   bigip_control.Access
   bigip_control.LicenseStatus
   bigip_control.BaselineReadiness
   bigip_control.Statistics
   bigip_control.StatisticSample
   bigip_control.UnjoinedStatisticRow
   bigip_control.RefusedStatistic
   bigip_control.ObjectStatus
   bigip_control.Transaction
   bigip_control.Preview
   bigip_control.Estate
   bigip_control.AsyncEstate
   bigip_control.EstateTransaction
   bigip_control.Cohort
   bigip_control.ServingPath
   bigip_control.TrafficPlan
   bigip_control.PreparedEstate
   bigip_control.EstateStatus
   bigip_control.Stage
   bigip_control.transport.fixture.FixtureDevice
   bigip_control.AsyncAdaptor
   bigip_control.AsyncDevice
   bigip_control.RunStatus
   bigip_control.View
   bigip_control.SourceDifference
   bigip_control.Observation
   bigip_control.ObjectClassification
   bigip_control.FieldState
   bigip_control.Key
   bigip_control.Providers
   bigip_control.Place
   bigip_control.Connection
   bigip_control.RestDriver
   bigip_control.TmshDriver
   bigip_control.TmctlDriver
   bigip_control.TmuiDriver
   bigip_control.ArchiveDriver
   bigip_control.driver.ListDriver
   bigip_control.driver.CachedDriver
   bigip_control.driver.CacheStatus

.. autosummary::
   :toctree: api
   :template: autosummary/durable-run.rst
   :nosignatures:

   bigip_control.Run
   bigip_control.AsyncRun

.. autosummary::
   :toctree: api
   :template: autosummary/async-transaction.rst
   :nosignatures:

   bigip_control.AsyncTransaction

Prepare a transaction and choose when to switch
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :template: autosummary/prepared-handle.rst
   :nosignatures:

   bigip_control.Prepared
   bigip_control.AsyncPrepared

Read an outcome and revert a change
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :template: autosummary/commit-outcome.rst
   :nosignatures:

   bigip_control.CommitOutcome
   bigip_control.AsyncOutcome

Read a preview and an audit
~~~~~~~~~~~~~~~~~~~~~~~~~~~

A :class:`~bigip_control.Preview` and the audit of a
:class:`~bigip_control.CommitOutcome` give these classes. Each object is a
:class:`~bigip_control.Key`.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.preview.PreviewChange
   bigip_control.preview.PreviewUnit
   bigip_control.preview.PreviewGroup
   bigip_control.preview.PreviewNotice
   bigip_control.preview.AuditedField
   bigip_control.preview.CommitAudit

Read and synchronise a device group
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:meth:`~bigip_control.Device.config_sync_group` reads one device of a group.
The ConfigSync methods of an :class:`~bigip_control.Estate` read each peer, and
can push the configuration of one device to the group.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.config_sync.ConfigSyncRevision
   bigip_control.config_sync.ConfigSyncGroup
   bigip_control.config_sync.ConfigSyncTarget
   bigip_control.config_sync.ConfigSyncIntent
   bigip_control.config_sync.ConfigSyncEvidence
   bigip_control.config_sync.ConfigSyncPreview
   bigip_control.config_sync.ConfigSyncRecord
   bigip_control.config_sync.ConfigSyncReservation
   bigip_control.estate.EstateClosure

Read the software and the management network
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

A :class:`~bigip_control.Device` gives these classes for its boot volumes, its ISO
files, and the DNS and NTP lists of its management network.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.baseline.DnsSettings
   bigip_control.baseline.NtpSettings
   bigip_control.baseline.SoftwareRelease
   bigip_control.baseline.SoftwareImage
   bigip_control.baseline.SoftwareVolume
   bigip_control.baseline.SoftwareInventory

Read the state of Declarative Onboarding
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

A :class:`~bigip_control.Device` gives these classes for the installed extension,
its tasks, and the effect of a document.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.baseline.OnboardingExtension
   bigip_control.baseline.OnboardingTask
   bigip_control.baseline.OnboardingEntry
   bigip_control.baseline.OnboardingRefusal
   bigip_control.baseline.OnboardingObjectEffect
   bigip_control.baseline.OnboardingCommunityEffect
   bigip_control.baseline.OnboardingCommunityDifference
   bigip_control.baseline.OnboardingModuleEffect
   bigip_control.baseline.OnboardingPreview
   bigip_control.baseline.OnboardingFieldChange
   bigip_control.baseline.OnboardingUnmapped
   bigip_control.baseline.OnboardingChanges

Read errors from a view
~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.errors.NotLoadedError
   bigip_control.errors.InvalidError
   bigip_control.errors.UnsupportedError

.. _read-uncertain-and-partial-execution-errors:

Handle checked-operation errors
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.errors.BigipError
   bigip_control.errors.ConflictError
   bigip_control.errors.UnauthenticatedError
   bigip_control.errors.DeniedError
   bigip_control.errors.Native
   bigip_control.errors.NotFoundError
   bigip_control.errors.MissingInputError
   bigip_control.errors.UnavailableError
   bigip_control.errors.Try
   bigip_control.errors.ExhaustedError
   bigip_control.errors.CancelledError
   bigip_control.errors.RefusedError
   bigip_control.errors.DeadlineError
   bigip_control.errors.LostRaceError
   bigip_control.errors.IntegrityError
   bigip_control.errors.InternalError
   bigip_control.errors.StaleError
   bigip_control.errors.InDoubtError
   bigip_control.errors.LastAttempt
   bigip_control.errors.RunRef
   bigip_control.errors.PartialError


Error imports from ``bigip_control``
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

These imports provide the same error classes as ``bigip_control.errors``.

.. autosummary::
   :toctree: api
   :template: autosummary/class-alias.rst
   :nosignatures:

   bigip_control.BigipError
   bigip_control.ConflictError
   bigip_control.InDoubtError
   bigip_control.LostRaceError
   bigip_control.InvalidError
   bigip_control.NotFoundError
   bigip_control.PartialError
   bigip_control.RefusedError
   bigip_control.StaleError
   bigip_control.UnavailableError
   bigip_control.UnsupportedError

Network observations
~~~~~~~~~~~~~~~~~~~~

Read network configuration into a view before comparing values or preparing
a separate change.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.Vlan
   bigip_control.model.net.VlanInterface
   bigip_control.model.net.Interface
   bigip_control.model.net.Self
   bigip_control.model.net.Trunk
   bigip_control.model.net.RouteDomain
   bigip_control.model.net.RouteDomainLinks
   bigip_control.model.net.Route

Inspect saved management settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare management and application routes, then read the management
resolver and time-source settings by their singleton keys.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.sys.ManagementIp
   bigip_control.model.sys.ManagementRoute
   bigip_control.model.sys.Dns
   bigip_control.model.sys.Ntp

Read a topology snapshot
~~~~~~~~~~~~~~~~~~~~~~~~

The example reads an SCF, UCS or QKView. The snapshot must contain a virtual
server, its pool and monitor, an iRule and a BIG-IP DNS wide IP. The program
reads the fields that the snapshot contains. It opens no connection.

.. code-block:: sh

   python bindings/python/examples/adaptor/archive.py scf fixtures/archive-objects.scf

For another format, pass ``ucs`` or ``qkview`` and the path of your snapshot. The
optional third argument is the partition and folder. The default is
``/Tenant/App``.

.. literalinclude:: examples/archive.py
   :language: python

Inspect Wide IP A pool placement
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a saved Wide IP, its configured pool selection and each pool member's
placement. A snapshot provides configuration evidence.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.WideipA
   bigip_control.model.gtm.WideipAPool
   bigip_control.model.gtm.PoolA
   bigip_control.model.gtm.PoolAMember
   bigip_control.model.gtm.WideipAaaa
   bigip_control.model.gtm.WideipAaaaPool
   bigip_control.model.gtm.PoolAaaa
   bigip_control.model.gtm.PoolAaaaMember
   bigip_control.model.gtm.WideipCname
   bigip_control.model.gtm.WideipCnamePool
   bigip_control.model.gtm.PoolCname
   bigip_control.model.gtm.PoolCnameMember

Preview a REST request target
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:func:`bigip_control.driver.rest.request_target` encodes a v21 route template, the path
parameters and a query mapping. Do not escape the parameters. The function opens
no connection. The example prints the encoded target of a pool member.

.. code-block:: sh

   python bindings/python/examples/driver/rest_target.py

.. literalinclude:: examples/rest_target.py
   :language: python

Object identities
~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ObjectId
   bigip_control.model.ObjectPath
   bigip_control.model.Folder
   bigip_control.model.Partition
   bigip_control.model.MonitorPolicy
   bigip_control.model.parse_monitor_policy

Parse a pool monitor policy
~~~~~~~~~~~~~~~~~~~~~~~~~~~

Install the Python package. Then run
``python bindings/python/examples/adaptor/monitor_policy.py``. To parse your own policy,
pass a quoted tmsh monitor expression as the first argument.

.. literalinclude:: examples/monitor_policy.py
   :language: python

iControl REST routes
~~~~~~~~~~~~~~~~~~~~

A :class:`~bigip_control.driver.rest.Route` is a route template of the catalogue on a
:class:`~bigip_control.RestDriver`. The example sends one read-only request.

.. literalinclude:: examples/inspect_rest.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.driver.rest.request_target
   bigip_control.driver.rest.Route
   bigip_control.driver.rest.QueryValue
   bigip_control.driver.rest.Response

Workload associations
~~~~~~~~~~~~~~~~~~~~~

:class:`~bigip_control.Estate` and :class:`~bigip_control.AsyncEstate` resolve
a workload or an authority-qualified object through a caller-supplied resolver.
Read the original lookup, scope and source observations in the typed report.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.application.association.WorkloadId
   bigip_control.application.association.AssociationObject
   bigip_control.application.association.WorkloadAssociation
   bigip_control.application.association.AssociationSource
   bigip_control.application.association.AssociationReport

Device RRD history
~~~~~~~~~~~~~~~~~~

Read a bounded AVERAGE history window through a trusted REST connection.
The result owns its consolidated rows, the verified appliance identity,
and the observed cadence.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.driver.rest.rrd_history
   bigip_control.driver.rest.RRDDataset
   bigip_control.driver.rest.RRDQuery
   bigip_control.driver.rest.RRDSample
   bigip_control.driver.rest.RRDRow

Original RRD files
~~~~~~~~~~~~~~~~~~

Use :meth:`bigip_control.Device.rrd_archive` or
:meth:`bigip_control.AsyncDevice.rrd_archive` with a qualified host provider.
The result owns the original bytes and the verified snapshot receipt.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.profile.rrd_archive.RRDArchive
   bigip_control.profile.rrd_archive.RRDArchiveOrigin
   bigip_control.profile.rrd_archive.RRDArchiveRequest
   bigip_control.profile.rrd_archive.RRDArchiveReceipt
   bigip_control.profile.rrd_archive.RRDConsistency
   bigip_control.profile.rrd_archive.RRDArchiveProvider
   bigip_control.profile.rrd_archive.RRDArchiveStream

Custom REST transports
~~~~~~~~~~~~~~~~~~~~~~

Implement :meth:`bigip_control.transport.Exchange.send` to supply the HTTP
carrier for a REST connection. The callback takes a request and returns one
response for the driver to interpret.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.transport.Exchange
   bigip_control.transport.Request
   bigip_control.transport.Response

Estate preview and deployment
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :template: autosummary/observed-object.rst
   :nosignatures:

   bigip_control.estate.ObservedObject

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.estate.Estate
   bigip_control.estate.EstatePreview
   bigip_control.estate.PlannedChange
   bigip_control.estate.DeploymentBlocker
   bigip_control.estate.DeploymentCheck
   bigip_control.estate.FixtureBackend
   bigip_control.estate.check_deployment
   bigip_control.estate.deploy
   bigip_control.estate.Authority
   bigip_control.estate.DesiredObject
   bigip_control.estate.PoolMemberSpec
   bigip_control.estate.PoolConfiguration
   bigip_control.estate.ListenerConfiguration
   bigip_control.estate.MonitorConfiguration
   bigip_control.estate.DNSConfiguration
   bigip_control.estate.RuleConfiguration
   bigip_control.estate.Manifest
   bigip_control.estate.ManifestInput
   bigip_control.estate.Configuration
   bigip_control.estate.ServingPath
   bigip_control.estate.preview
   bigip_control.estate.ConnectedDriver
   bigip_control.estate.ConnectedPreview
   bigip_control.estate.FixtureWrite
   bigip_control.estate.Observation
   bigip_control.estate.ObservationState
   bigip_control.estate.PreviewStep
   bigip_control.estate.ReadDiagnostic
   bigip_control.estate.RehearsalResult
   bigip_control.estate.preview_with_drivers
   bigip_control.estate.rehearse

.. _estate-rehearse-failed-dns:

Rehearse a failed DNS publication
^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

Install the Python package. Then run
``python bindings/python/examples/estate/estate.py rollback fixtures/estate/checkout-rehearsal.json``
from the repository root. The fixture refuses the publication at the DNS
authority after the LTM changes. The script makes sure that the compensation is
complete. Each :class:`bigip_control.estate.FixtureWrite` holds the
:class:`bigip_control.model.ObjectId` of its object, with the name, kind and
partition. If the authority supplied a qualified name, the path is a
:class:`bigip_control.model.ObjectPath` with a folder and a partition.

.. image:: examples/estate.svg
   :alt: Python fixture deployment with reverse-order compensation across DNS and LTM.

.. literalinclude:: examples/estate.py
   :language: python

Extend an estate
~~~~~~~~~~~~~~~~

A program can add a kind of object, a placement rule, an allocator and names to an
estate. The example uses a simulated device, so it needs no BIG-IP system.

.. literalinclude:: examples/extension.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.EstateDefinition
   bigip_control.EstateSnapshot
   bigip_control.Allocations
   bigip_control.names_for_placement
   bigip_control.extension.Allocator
   bigip_control.extension.NamingPolicy
   bigip_control.extension.ExtensionError
   bigip_control.extension.Delivery
   bigip_control.extension.adopted
   bigip_control.extension.Query
   bigip_control.extension.Family
   bigip_control.extension.Candidates
   bigip_control.extension.Candidate
   bigip_control.extension.Proposal
   bigip_control.extension.Allocation
   bigip_control.extension.Object
   bigip_control.extension.Binding
   bigip_control.extension.Proof
   bigip_control.extension.Reservation
   bigip_control.extension.Identity
   bigip_control.extension.NameRequest
   bigip_control.extension.ProposedName
   bigip_control.extension.NameBinding
   bigip_control.extension.Authorities
   bigip_control.extension.Facts
   bigip_control.extension.PolicySource

Application rollouts
~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.application.BlueGreen
   bigip_control.application.Canary
   bigip_control.application.Ingress
   bigip_control.application.Release
   bigip_control.application.TrafficAllocation
   bigip_control.application.WeightedTarget
   bigip_control.application.StageStep
   bigip_control.application.ReleasePlan
   bigip_control.application.ReleaseStage
   bigip_control.application.plan

Plan a two-site canary
^^^^^^^^^^^^^^^^^^^^^^

From the repository root, run
``python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json``.
The example prints each stage, with its allocations before and after the change.

.. image:: examples/canary.svg
   :alt: Python plans an east canary at 500 basis points followed by promotion at both sites.

.. literalinclude:: examples/estate.py
   :language: python

Move traffic with your own strategy
^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

A program can replace the strategy of a release, and the control that moves the traffic
on a device. The example uses two simulated peers.

.. literalinclude:: examples/traffic.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.release.traffic_stages
   bigip_control.release.TrafficControl
   bigip_control.release.ReleaseView
   bigip_control.release.Scope
   bigip_control.release.StageIntent
   bigip_control.release.TrafficStage
   bigip_control.release.Share
   bigip_control.release.ReleaseRecord
   bigip_control.release.Strategy
   bigip_control.release.TrafficScopes
   bigip_control.release.FULL
   bigip_control.release.ReleaseRecord

Read audit and LTM log evidence
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use a reader for one provisioned device and log file. The host verifies the
origin and supplies newline-framed bytes with a timezone-aware receipt time.
Feed at most 16 KiB per call. Collect typed hints from each batch, then use a
fresh observation to establish the state of the affected object.

.. code-block:: python

   from datetime import datetime, timezone
   from bigip_control.adaptor.logs import LogOrigin, LogReader, LogSource

   reader = LogReader(LogOrigin(LogSource.AUDIT, "site", "machineId:lab", "21.1.0.4", "0.0.3"))
   batch = reader.push(chunk, received_at=datetime.now(timezone.utc))

For transport loss or rotation that interrupts continuity, call
:meth:`~bigip_control.adaptor.logs.LogReader.interrupted` and reconcile the
affected source. Resume with bytes at the start of a fresh record. Earlier
batches retain their origin and receipt time.

.. autoclass:: bigip_control.adaptor.logs.LogReader
   :members:

iRule profiling
~~~~~~~~~~~~~~~

:func:`bigip_control.profile.parse_timing` decodes the original UTF-8 body of a
stats response for one rule path. The arguments of this example are the rule path
and the name of a JSON file. It prints the event, the execution count, the minimum
cycles and the abort count. A dash means that the response does not contain the
counter.

.. literalinclude:: examples/timing.py
   :language: python

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
qualified rule path to the program below. The driver compares the device identity
before and after the read, and returns the identity in the sample.

.. literalinclude:: examples/sample_timing.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.profile.BytecodeRecord
   bigip_control.profile.Bytecode
   bigip_control.profile.Capture
   bigip_control.profile.Frame
   bigip_control.profile.OpcodeOccurrence
   bigip_control.profile.StackCount
   bigip_control.profile.SourceRange
   bigip_control.profile.Operand
   bigip_control.profile.Instruction
   bigip_control.profile.BasicBlock
   bigip_control.profile.FlowEdge
   bigip_control.profile.ControlFlow
   bigip_control.profile.Disassembly
   bigip_control.profile.Replay
   bigip_control.profile.EventTiming
   bigip_control.profile.RuleTiming
   bigip_control.profile.DeviceIdentity
   bigip_control.profile.TimingSample
   bigip_control.profile.parse_timing
   bigip_control.profile.sample_timing
   bigip_control.profile.replay
   bigip_control.profile.disassemble

Configured certificate expiry
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Load the certificate file kind, then use
:func:`bigip_control.tls.certificate_expiry_inventory` to project file-level
expiry from the view. This applies to both synchronous and asynchronous loads.
The report separates an inventory refusal from unavailable expiry on one file.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.tls.certificate_expiry_inventory
   bigip_control.tls.CertificateExpiryInventory
   bigip_control.tls.CertificateFileExpiry
   bigip_control.tls.ExpiryUnavailable
   bigip_control.tls.ExpiryState
   bigip_control.tls.UnreadReason
   bigip_control.tls.InventoryRefusal

Configured TLS findings
~~~~~~~~~~~~~~~~~~~~~~~

Project certificate details with :func:`bigip_control.tls.certificate_findings`,
and effective SSL profiles with :func:`bigip_control.tls.ssl_profile_findings`.
Both accept any loaded view. The SDK keeps unread certificate files and
preserves the distinction between unresolved and known-empty profile groups.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.tls.certificate_findings
   bigip_control.tls.ssl_profile_findings
   bigip_control.tls.CertificateFindings
   bigip_control.tls.Certificate
   bigip_control.tls.CertificatePublicKey
   bigip_control.tls.UnreadCertificate
   bigip_control.tls.SslProfile
   bigip_control.tls.SslSide
   bigip_control.tls.CipherSuites
   bigip_control.tls.CipherGroup

Fleet TLS rollout verification
------------------------------

Use :func:`bigip_control.tls_rollout.verify_rollout` to reconcile independent
configuration and handshake evidence for the approved fleet scope. It runs
locally and returns the fleet holds and per-selection outcomes.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.tls_rollout.verify_rollout
   bigip_control.tls_rollout.observe_serving
   bigip_control.tls_rollout.serving_trust_revision
   bigip_control.tls_rollout.Attribution
   bigip_control.tls_rollout.Rollout
   bigip_control.tls_rollout.ServingPath
   bigip_control.tls_rollout.Selector
   bigip_control.tls_rollout.LeafIdentity
   bigip_control.tls_rollout.RequiredSelection
   bigip_control.tls_rollout.ConfiguredSelection
   bigip_control.tls_rollout.ConfiguredInventory
   bigip_control.tls_rollout.HandshakeProof
   bigip_control.tls_rollout.RolloutVerification
   bigip_control.tls_rollout.SelectionVerification
   bigip_control.tls_rollout.ScopeHold
   bigip_control.tls_rollout.SelectionStatus

Application HTTP probes
-----------------------

Use :func:`bigip_control.transport.http_probe.observe` for a bounded,
exact-protocol application request on a pinned native socket. The
request separates the literal network endpoint from the HTTP authority
and records the observed TLS trust when enabled.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.transport.http_probe.observe
   bigip_control.transport.http_probe.Request
   bigip_control.transport.http_probe.Evidence
   bigip_control.transport.http_probe.Protocol
   bigip_control.transport.http_probe.Method
   bigip_control.transport.http_probe.Plain
   bigip_control.transport.http_probe.TLS
   bigip_control.transport.http_probe.Verified

Serving TLS probe
-----------------

Use :func:`bigip_control.transport.tls.probe_handshake` to verify one fresh
connection to a literal serving address. Supply the DNS verification name,
explicit PEM roots and a timeout. Both SNI modes verify the name. The
observation owns the serving certificate and trust-root-set fingerprint.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.transport.tls.probe_handshake
   bigip_control.transport.tls.HandshakeObservation
   bigip_control.transport.tls.SniMode

Inspect a verified TLS connection
---------------------------------

Use :func:`bigip_control.transport.tls.inspect_handshake` to see the actual
socket addresses alongside the leaf and use the same verified connection for
reviewed application data. The callback can retain the copied evidence. Use
the connection only during that callback and use its remaining deadline to
bound external work.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.transport.tls.inspect_handshake
   bigip_control.transport.tls.TLSConnection
   bigip_control.transport.tls.SocketEndpoint

Exact TCP connection evidence
-----------------------------

Use :func:`bigip_control.adaptor.tcp.listener_tcp_connection` to attribute an
exact tuple to the reviewed local-only or floating listener binding. The
result distinguishes absence, one row and ambiguity. Choose
:func:`bigip_control.adaptor.tcp.owned_tcp_connection` to verify a floating
group independently, or :func:`bigip_control.adaptor.tcp.exact_tcp_connection`
to check only the tuple and physical identity.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.adaptor.tcp.exact_tcp_connection
   bigip_control.adaptor.tcp.owned_tcp_connection
   bigip_control.adaptor.tcp.listener_tcp_connection
   bigip_control.adaptor.tcp.TCPTuple
   bigip_control.adaptor.tcp.TCPOwnerScope
   bigip_control.adaptor.tcp.TCPListenerScope
   bigip_control.adaptor.tcp.TCPConnection
   bigip_control.adaptor.tcp.TCPMatch
   bigip_control.adaptor.tcp.TCPSample

Associate a verified TLS handshake with the exact TCP row on the same socket
using :func:`bigip_control.adaptor.tcp.observe_tls_listener`. Supply the
physical member, reviewed listener, route domain and explicit TLS roots.
The result holds the actual local and peer socket addresses and the owned
sample. A single timeout covers the handshake and management evidence.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.adaptor.tcp.observe_tls_listener
   bigip_control.adaptor.tcp.TLSListenerObservation

Connection table
~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
listener port to this example. The driver returns native :mod:`ipaddress`
objects. The two legs of a connection have separate counters. The direction of a
counter is relative to the appliance.

.. literalinclude:: examples/sample_connections.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.profile.connections.ConnectionEndpoint
   bigip_control.profile.connections.LegCounters
   bigip_control.profile.connections.Connection
   bigip_control.profile.connections.ConnectionTable
   bigip_control.profile.connections.ConnectionSample
   bigip_control.profile.connections.sample_connections

Count scoped persistence records
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use :class:`bigip_control.PersistenceQuery` with a device whose driver has a
protected tmsh carrier.

.. code-block:: python

   from bigip_control import PersistenceQuery

   query = PersistenceQuery.pool_member("/Tenant/web", "192.0.2.10", 443, route_domain=0)
   sample = device.persistence_count(query, timeout=5)
   print(sample.member, sample.build, sample.read_started_at, sample.records)

Use ``await device.persistence_count(query)`` with the asynchronous adaptor.
``PersistenceQuery.client`` and ``PersistenceQuery.node`` accept scoped IP
lookups. Use ``route_domain`` for a BIG-IP route domain. Unavailable or incomplete
evidence raises an error. Each count carries its query and physical member,
and contains no persistence keys.

Read an AS3 document
~~~~~~~~~~~~~~~~~~~~

Use :func:`bigip_control.document.as3.parse` to check a local declaration and
follow its typed objects. To apply a configuration, use a separate deployment
operation.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.Document
   bigip_control.document.DocumentObject
   bigip_control.document.DocumentNode
   bigip_control.document.DocumentUser
   bigip_control.document.Objects
   bigip_control.document.UnknownObject
   bigip_control.document.as3.parse
   bigip_control.document.as3.Adc
   bigip_control.document.as3.Tenant
   bigip_control.document.as3.Application
   bigip_control.document.as3.ServiceHttp
   bigip_control.document.as3.ServiceHttps
   bigip_control.document.as3.TlsServer
   bigip_control.document.as3.TlsServerCertificates
   bigip_control.document.as3.Certificate
   bigip_control.document.as3.TlsClient
   bigip_control.document.as3.Pool
   bigip_control.document.as3.PoolMember
   bigip_control.document.as3.PoolMemberStatic
   bigip_control.document.as3.Monitor
   bigip_control.document.as3.MonitorHttp
   bigip_control.document.as3.IRule

Read declared HTTP settings for an HTTPS service
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the declared HTTP profile and follow the two HTTP/2 settings separately.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.HttpProfile
   bigip_control.document.as3.HttpProfileReverse
   bigip_control.document.as3.Http2Profile
   bigip_control.document.as3.ServiceHttpsProfileHttp2

Read an onboarding declaration
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use :func:`bigip_control.document.onboarding.parse` to check a local
Declarative Onboarding document and inspect the native objects it describes.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.parse
   bigip_control.document.onboarding.Device
   bigip_control.document.onboarding.SelfIp
   bigip_control.document.onboarding.Vlan
   bigip_control.document.onboarding.VlanInterfaces
   bigip_control.document.onboarding.RouteDomain
   bigip_control.document.onboarding.Route
   bigip_control.document.onboarding.Tenant
   bigip_control.document.onboarding.User
   bigip_control.document.onboarding.UserRegular
   bigip_control.document.onboarding.UserRegularPartitionAccess
   bigip_control.document.onboarding.PartitionAccess
   bigip_control.model.auth.User
   bigip_control.document.DeviceLink
   bigip_control.document.Finding

Read FAST template parameters
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:func:`bigip_control.document.fast.parse` can select typed parameters for a
recognised FAST template. Inspect how it represents a custom template before
using the parameter values.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.fast.parse
   bigip_control.document.fast.FastApplicationDefinition
   bigip_control.document.fast.FastApplicationDefinitionBigipFastTemplatesHttp
   bigip_control.document.fast.HttpParameters
   bigip_control.document.fast.HttpParametersPoolMembers

Read TCP and UDP template member inputs
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare a direct address list with a link to a configured node.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.fast.FastApplicationDefinitionBigipFastTemplatesTcp
   bigip_control.document.fast.TcpParameters
   bigip_control.document.fast.TcpParametersPoolMembers
   bigip_control.document.fast.FastApplicationDefinitionBigipFastTemplatesUdp
   bigip_control.document.fast.UdpParameters
   bigip_control.document.fast.UdpParametersExistingPoolMembers

Read DNS discovery and monitor inputs
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare a requested query monitor with a link to an existing monitor.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.fast.FastApplicationDefinitionBigipFastTemplatesDns
   bigip_control.document.fast.DnsParameters
   bigip_control.document.fast.DnsParametersServiceDiscovery
   bigip_control.document.fast.DnsParametersPoolMembers

Read iApps and Declarative API input
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect typed local input for an iApps service, an iApps LX block or a
Declarative API application. Use a separate operation to apply it.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.iapps.parse
   bigip_control.document.iapps.Service
   bigip_control.document.iapps.Table
   bigip_control.document.iapps.Row
   bigip_control.document.iapps_lx.parse
   bigip_control.document.iapps_lx.Block
   bigip_control.document.iapps_lx.Property
   bigip_control.document.iapps_lx.PropertyNumber
   bigip_control.document.iapps_lx.PropertyReference
   bigip_control.document.iapps_lx.PropertyBoolean
   bigip_control.document.iapps_lx.PropertyMetaData
   bigip_control.document.iapps_lx.BlockConfigProcessorAffinity
   bigip_control.document.declarative_api.parse
   bigip_control.document.declarative_api.Application
   bigip_control.document.declarative_api.Resource

iApps LX package and input review
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect a supplied block package, audit settings, child references and
structured inputs before preparing a checked action.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.iapps_lx.BlockSourcePackage
   bigip_control.document.iapps_lx.BlockAudit
   bigip_control.document.iapps_lx.BlockSubBlocks
   bigip_control.document.iapps_lx.PropertyString
   bigip_control.document.iapps_lx.PropertyMetaDataUiHints
   bigip_control.document.iapps_lx.PropertyMetaDataUiHintsList
   bigip_control.document.iapps_lx.PropertyProperties

Plan a declared application
~~~~~~~~~~~~~~~~~~~~~~~~~~~

The Declarative API of BIG-IP 21.1 holds all the objects of one application in
one declaration. :func:`bigip_control.driver.declared.plan` compares two declarations
and opens no connection. :func:`bigip_control.driver.declared.check`
shows what prevents the plan on a device.

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the path
of the application to this example. To change it, draft a workload with
``Device.declared_workload``, load its baseline, review the preview and commit
through the transaction.

.. literalinclude:: examples/declared.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.driver.declared.Resource
   bigip_control.driver.declared.Declaration
   bigip_control.driver.declared.plan
   bigip_control.driver.declared.Plan
   bigip_control.driver.declared.Action
   bigip_control.driver.declared.Change
   bigip_control.driver.declared.ResourceAction
   bigip_control.driver.declared.Member
   bigip_control.driver.declared.Applications
   bigip_control.driver.declared.ApplicationRead
   bigip_control.driver.declared.ObservedApplication
   bigip_control.driver.declared.ObservedResource
   bigip_control.driver.declared.Check
   bigip_control.driver.declared.Blocker
   bigip_control.driver.declared.BlockerReason
   bigip_control.driver.declared.Comparison
   bigip_control.driver.declared.Unconfirmed
   bigip_control.driver.declared.Doubt
   bigip_control.driver.declared.Applied
   bigip_control.driver.declared.ApplyError
   bigip_control.driver.declared.Outcome
   bigip_control.driver.declared.DeclarationError
   bigip_control.driver.declared.DeclarationReason
   bigip_control.driver.declared.applications
   bigip_control.driver.declared.application
   bigip_control.driver.declared.check
   bigip_control.driver.declared.compare
   bigip_control.driver.declared.ComparedApplication
   bigip_control.driver.declared.rehearse
   bigip_control.driver.declared.Fault

Review an AS3 tenant
~~~~~~~~~~~~~~~~~~~~

``Device.as3_workload(document, tenant="Shop", owner="payments")`` drafts
deployment for the entire named tenant. Drafting makes no device request.
Call ``transaction.compare()`` to run AS3 comparison and load the baseline,
then review ``transaction.preview()``. Comparison requires write permission
because AS3 can record comparison state on the device. It leaves the draft
unadmitted. The asynchronous adaptor uses ``await transaction.compare()``.

Use any tmsh component
~~~~~~~~~~~~~~~~~~~~~~

:func:`bigip_control.driver.tmsh.read` reads any component, and a
:class:`~bigip_control.driver.tmsh.Writer` changes the device. Set ``BIGIP_HOST``,
``BIGIP_USERNAME``, ``BIGIP_PASSWORD`` and ``BIGIP_KNOWN_HOSTS``. Then pass the path of a
pool and a description to this example. To use iControl REST, set
``BIGIP_TMSH_TRANSPORT=rest``.

.. literalinclude:: examples/tmsh_change.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.driver.tmsh.Query
   bigip_control.driver.tmsh.Action
   bigip_control.driver.tmsh.Output
   bigip_control.driver.tmsh.Entry
   bigip_control.driver.tmsh.read
   bigip_control.driver.tmsh.Writer
   bigip_control.driver.tmsh.Command
   bigip_control.driver.tmsh.Argument
   bigip_control.driver.tmsh.Verb
   bigip_control.driver.tmsh.Mode
   bigip_control.driver.tmsh.Delivery
   bigip_control.driver.tmsh.ChangeError

Supply the secrets of a plan
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

A plan has a :class:`~bigip_control.secret.SecretToken` in place of each secret.
:func:`bigip_control.estate.secrets` lists the tokens for each authority. A
:class:`~bigip_control.secret.SecretMap` says where each secret is and which
applications can use it. It contains no secret.

A :class:`~bigip_control.secret.SecretAgent` has a function for each kind of
source. Pass the path of a map and the path of a manifest to this example.

.. literalinclude:: examples/agent_secrets.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.secret.SecretToken
   bigip_control.secret.SecretMap
   bigip_control.secret.SecretLookup
   bigip_control.secret.SecretAgent
   bigip_control.secret.SecretSource
   bigip_control.secret.SecretResolver
   bigip_control.secret.Found
   bigip_control.secret.resolve
   bigip_control.secret.SecretValue
   bigip_control.secret.SecretError
   bigip_control.secret.SecretReason
   bigip_control.secret.EnvSecretResolver
   bigip_control.secret.DotEnvSecretResolver
   bigip_control.secret.KeyValueSecretResolver
   bigip_control.secret.ArgumentSecretResolver
   bigip_control.secret.ChainSecretResolver
   bigip_control.estate.secrets

Read a pool's configured members
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
qualified pool path to this example. If the driver cannot make sure that the
collection is complete, the member list is not known and the example stops. A member
without an IP address has a dash.

One :meth:`~bigip_control.Device.load` reads the members, the monitor and the
revision together. To print the monitor policy too, pass ``--with-monitor``.

.. literalinclude:: examples/pool_members.py
   :language: python

Read TCP monitor timing
~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
qualified monitor path to the script. It prints the interval and the timeout in
seconds, and the revision.

.. literalinclude:: examples/monitor_timing.py
   :language: python

Read a virtual server's configuration
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
qualified path of the virtual server to the script. A
:class:`bigip_control.model.ltm.Virtual` gives the listener, the optional pool and
the ordered iRules of one observation, with one revision. If the driver did not read
a field, its property raises ``NotLoadedError``.

To read through tmsh on the HTTPS connection, pass ``--tmsh``. The result has the
same type.

.. literalinclude:: examples/virtual_configuration.py
   :language: python

Follow linked objects and plan changes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:meth:`~bigip_control.Device.load` reads linked objects into an
immutable view. Each object has links to the objects that it uses, and
``used_by`` gives the objects that use it. A draft holds changes to a view, and
:meth:`~bigip_control.model.objects.Draft.preview` puts the changes in a safe order. These
functions do not write to a device.

A rename changes each link to the object. You cannot delete an object that is in
use. The refusal lists its users. A read from a live device cannot prove that an
object is unused. Thus, plan deletions from a UCS archive or from the full
configuration as text.

.. literalinclude:: examples/objects.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.objects.View
   bigip_control.model.objects.Draft
   bigip_control.model.objects.Value
   bigip_control.model.objects.NotRecognisedError
   bigip_control.model.objects.Record
   bigip_control.model.objects.ObjectT
   bigip_control.model.objects.T
   bigip_control.model.objects.text
   bigip_control.model.objects.number
   bigip_control.model.objects.flag
   bigip_control.model.objects.address
   bigip_control.model.objects.destination
   bigip_control.model.objects.BigipObject
   bigip_control.model.objects.ObjectRef
   bigip_control.model.objects.LinkError
   bigip_control.model.objects.LinkState
   bigip_control.model.objects.Uses
   bigip_control.model.objects.Ltm
   bigip_control.model.objects.Objects
   bigip_control.model.objects.Virtual
   bigip_control.model.objects.Pool
   bigip_control.model.objects.PoolMembers
   bigip_control.model.objects.Parts
   bigip_control.model.objects.PoolMember
   bigip_control.model.objects.Node
   bigip_control.model.objects.Rule
   bigip_control.model.objects.VirtualLinks
   bigip_control.model.objects.PoolMemberLinks
   bigip_control.model.objects.PoolLinks
   bigip_control.model.objects.Links
   bigip_control.model.objects.Link
   bigip_control.model.objects.LinkList
   bigip_control.model.objects.Reason
   bigip_control.model.objects.ObjectNotFoundError
   bigip_control.model.objects.Use
   bigip_control.model.objects.Refusal
   bigip_control.model.objects.Plan
   bigip_control.model.objects.PlanBlockedError
   bigip_control.model.objects.Review
   bigip_control.model.objects.Step
   bigip_control.model.objects.Move
   bigip_control.model.objects.Create
   bigip_control.model.objects.Delete
   bigip_control.model.objects.Change
   bigip_control.model.objects.Setting
   bigip_control.model.objects.User
   bigip_control.model.objects.EditError
   bigip_control.model.ltm.Virtual
   bigip_control.model.ltm.VirtualLinks
   bigip_control.model.ltm.VirtualEdit
   bigip_control.model.ltm.VirtualProfile
   bigip_control.model.ltm.VirtualProfileLinks
   bigip_control.model.ltm.VirtualProfileEdit
   bigip_control.model.ltm.VirtualAddress
   bigip_control.model.ltm.VirtualAddressLinks
   bigip_control.model.cm.TrafficGroup
   bigip_control.model.cm.DeviceGroup
   bigip_control.model.cm.DeviceGroupDevice
   bigip_control.model.cm.DeviceObject
   bigip_control.model.ltm.Snat
   bigip_control.model.ltm.SnatLinks
   bigip_control.model.ltm.Snatpool
   bigip_control.model.ltm.SnatpoolLinks
   bigip_control.model.ltm.SnatTranslation
   bigip_control.model.ltm.SnatTranslationLinks
   bigip_control.model.ltm.Pool
   bigip_control.model.ltm.PoolEdit
   bigip_control.model.ltm.PoolMember
   bigip_control.model.ltm.MonitorTcp
   bigip_control.model.ltm.MonitorTcpLinks
   bigip_control.model.ltm.MonitorHttp
   bigip_control.model.ltm.MonitorHttpLinks
   bigip_control.model.ltm.ProfileHttp
   bigip_control.model.ltm.ProfileHttpLinks
   bigip_control.model.ltm.ProfileHttp2
   bigip_control.model.ltm.ProfileHttp2Links
   bigip_control.model.ltm.ProfileHttpEdit
   bigip_control.model.ltm.ProfileHttp2Edit
   bigip_control.model.ltm.PersistenceCookie
   bigip_control.model.ltm.PersistenceCookieLinks
   bigip_control.model.ltm.PersistenceSourceAddr
   bigip_control.model.ltm.PersistenceSourceAddrLinks
   bigip_control.model.ltm.PoolMemberEdit
   bigip_control.model.ltm.Node
   bigip_control.model.ltm.NodeEdit
   bigip_control.model.ltm.Rule
   bigip_control.model.ltm.DataGroupInternal
   bigip_control.model.ltm.DataGroupInternalRecord
   bigip_control.model.ltm.DataGroupExternal
   bigip_control.model.ltm.DataGroupExternalLinks
   bigip_control.model.ltm.DataGroupExternalEdit
   bigip_control.model.sys.FileDataGroup
   bigip_control.model.addresses.IPv4Destination
   bigip_control.model.addresses.IPv6Destination

Read native proxy profile settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read configured HTTP CONNECT and SOCKS policy values from loaded profile objects.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileHttpProxyConnect
   bigip_control.model.ltm.ProfileSocks

Read attached LTM profile settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow a saved attachment to inspect the configured OneConnect, FastL4, HTTP compression or WebSocket profile.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileOneConnect
   bigip_control.model.ltm.ProfileFastl4
   bigip_control.model.ltm.ProfileHttpCompression
   bigip_control.model.ltm.ProfileWebsocket

Read native telemetry profile settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read saved flow, log, counter and TCP analytics settings before inspecting traffic evidence.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileNetflow
   bigip_control.model.ltm.ProfileRequestLog
   bigip_control.model.ltm.ProfileStatistics
   bigip_control.model.ltm.ProfileTcpAnalytics

Read native BFD settings
~~~~~~~~~~~~~~~~~~~~~~~~

Read saved BFD timers for the named VLAN and multihop peers, and follow the route domain.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.RoutingBfd
   bigip_control.model.net.RoutingBfdLinks
   bigip_control.model.net.RoutingBfdVlan
   bigip_control.model.net.RoutingBfdMultihopPeer

Inspect IP addresses and route domains
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.addresses.ScopedIPv4Address
   bigip_control.model.addresses.ScopedIPv6Address
   bigip_control.model.addresses.Port
   bigip_control.model.addresses.Network
   bigip_control.model.addresses.ProbeTarget
   bigip_control.model.addresses.parse_address
   bigip_control.model.addresses.scoped_address
   bigip_control.model.addresses.destination
   bigip_control.model.addresses.Address
   bigip_control.model.addresses.Destination
   bigip_control.model.addresses.PlainAddress


Read native neighbour and router advertisement settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read saved address mappings, advertisement intervals and IPv6 prefix lifetimes.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.Arp
   bigip_control.model.net.Ndp
   bigip_control.model.net.RouterAdvertisement
   bigip_control.model.net.RouterAdvertisementPrefix

Inspect the Client SSL certificate path
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the named certificate and key choices linked from a client-side listener.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileClientSsl
   bigip_control.model.ltm.ProfileClientSslCertKeyChain
   bigip_control.model.ltm.ProfileClientSslLinks
   bigip_control.model.ltm.ProfileClientSslCertKeyChainLinks
   bigip_control.model.ltm.ProfileServerSsl
   bigip_control.model.ltm.ProfileClientSslEdit
   bigip_control.model.ltm.ProfileServerSslEdit
   bigip_control.model.sys.FileSslCert
   bigip_control.model.sys.FileSslCertLinks
   bigip_control.model.sys.FileSslKey

Read native routing filter entries
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read configured prefix and BGP community rules, and check which values the view can supply.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.RoutingPrefixList
   bigip_control.model.net.RoutingPrefixListEntry
   bigip_control.model.net.RoutingCommunityList
   bigip_control.model.net.RoutingCommunityListEntry

Firewall rule source references
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the configured lists on a named firewall rule and inspect the draft of a
replacement before commit.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.security.FirewallPolicy
   bigip_control.model.security.FirewallPolicyRule
   bigip_control.model.security.FirewallPolicyRuleLinks
   bigip_control.model.security.FirewallPolicyEdit
   bigip_control.model.security.FirewallPolicyRuleEdit

TCP profile inheritance
~~~~~~~~~~~~~~~~~~~~~~~

Read a saved TCP profile and inspect the defaults it names separately from the
values reported on the child.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileTcp
   bigip_control.model.ltm.ProfileTcpLinks

Local traffic policy rules and strategy
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a saved local traffic policy, inspect the ordinals of its rules and follow
its link to the match strategy.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.Policy
   bigip_control.model.ltm.PolicyLinks
   bigip_control.model.ltm.PolicyRule
   bigip_control.model.ltm.PolicyStrategy

DNS pools for mail and service records
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read saved MX, SRV and NAPTR Wide IP placements, DNS pools and configured
member entries for each record type.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.WideipMx
   bigip_control.model.gtm.WideipMxPool
   bigip_control.model.gtm.PoolMx
   bigip_control.model.gtm.PoolMxMember
   bigip_control.model.gtm.WideipSrv
   bigip_control.model.gtm.WideipSrvPool
   bigip_control.model.gtm.PoolSrv
   bigip_control.model.gtm.PoolSrvMember
   bigip_control.model.gtm.WideipNaptr
   bigip_control.model.gtm.WideipNaptrPool
   bigip_control.model.gtm.PoolNaptr
   bigip_control.model.gtm.PoolNaptrMember

DNS servers and data centres
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the devices, service endpoints and data centre associated with a saved
BIG-IP DNS server object.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.Server
   bigip_control.model.gtm.ServerLinks
   bigip_control.model.gtm.ServerDevice
   bigip_control.model.gtm.ServerVirtualServer
   bigip_control.model.gtm.ServerVirtualServerLinks
   bigip_control.model.gtm.Datacenter

DNS listeners and their profiles
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the saved receiving endpoint, configured VLANs and forwarding pool, and
load the named DNS profile by its attachment name.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.Listener
   bigip_control.model.gtm.ListenerLinks
   bigip_control.model.gtm.ListenerProfile
   bigip_control.model.ltm.ProfileDns
   bigip_control.model.ltm.ProfileDnsLinks

AS3 transport services and address references
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read declared TCP and UDP endpoints, identify address reuse and follow each
service's profile references.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.ServiceTcp
   bigip_control.document.as3.ServiceTcpProfileTcp
   bigip_control.document.as3.ServiceUdp
   bigip_control.document.as3.TcpProfile
   bigip_control.document.as3.UdpProfile
   bigip_control.document.as3.ServiceAddress

AS3 endpoint policy conditions and actions
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect a declared hostname rule and follow each forwarding target to a
local declaration block or a named device object.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.EndpointPolicy
   bigip_control.document.as3.EndpointPolicyRule
   bigip_control.document.as3.PolicyCondition
   bigip_control.document.as3.PolicyConditionHttpHost
   bigip_control.document.as3.PolicyCompareString
   bigip_control.document.as3.PolicyAction
   bigip_control.document.as3.PolicyActionForward
   bigip_control.document.as3.PolicyActionForwardSelect

DNS prober pool selection
~~~~~~~~~~~~~~~~~~~~~~~~~

Follow the pool selected by a DNS data centre and read its saved member
selection settings.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.DatacenterLinks
   bigip_control.model.gtm.ProberPool
   bigip_control.model.gtm.ProberPoolMember

AS3 data group records and file references
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the storage and key types of each declaration, then inspect its typed
records or device file reference.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.DataGroup
   bigip_control.document.as3.DataGroupInternal
   bigip_control.document.as3.DataGroupExternal
   bigip_control.document.as3.DataGroupInternalString
   bigip_control.document.as3.DataGroupRecordsStringRecords
   bigip_control.document.as3.DataGroupInternalIp
   bigip_control.document.as3.DataGroupRecordsIpRecords
   bigip_control.document.as3.DataGroupInternalInteger
   bigip_control.document.as3.DataGroupRecordsIntegerRecords

LTM pool, member and node link evidence
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare named but unloaded targets, a followed node and a field that the saved
source supplies as opaque evidence.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.PoolLinks
   bigip_control.model.ltm.PoolMemberLinks
   bigip_control.model.ltm.NodeLinks

iRule source previews and references
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the saved rule and reference evidence, then inspect the planned effect of
a local source draft.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.RuleEdit
   bigip_control.model.ltm.RuleLinks

AS3 HTTP path and response actions
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the declared path comparison, redirect and response header choices.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.PolicyConditionHttpUri
   bigip_control.document.as3.PolicyActionHttpRedirect
   bigip_control.document.as3.PolicyActionHttpHeader
   bigip_control.document.as3.PolicyActionHttpHeaderInsert
   bigip_control.document.as3.PolicyActionHttpHeaderReplace
   bigip_control.document.as3.PolicyActionHttpHeaderRemove

AS3 persistence choices and fallback
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the persistence methods a service declares and inspect its cookie and
source-address settings separately.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.Persist
   bigip_control.document.as3.PersistCookie
   bigip_control.document.as3.PersistCookieInsert
   bigip_control.document.as3.PersistSourceAddress

AS3 DNS A-record answer path
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow a declared A-record domain through the pool, server devices and monitor.
Keep the native reference paths for later device observation.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.GslbDomain
   bigip_control.document.as3.GslbDomainPools
   bigip_control.document.as3.GslbPool
   bigip_control.document.as3.GslbPoolA
   bigip_control.document.as3.GslbPoolMemberA
   bigip_control.document.as3.GslbServer
   bigip_control.document.as3.GslbServerBigip
   bigip_control.document.as3.GslbDataCenter
   bigip_control.document.as3.GslbServerDevice
   bigip_control.document.as3.GslbVirtualServer
   bigip_control.document.as3.GslbMonitor
   bigip_control.document.as3.GslbMonitorTcp

AS3 HTTPS, TCP and UDP health monitors
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the declared probe messages, timing and TLS settings of three named pool
monitors.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.MonitorHttps
   bigip_control.document.as3.MonitorTcp
   bigip_control.document.as3.MonitorUdp

AS3 source translation settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect a service's source translation pool and the settings of a separate
declared translation address.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.SnatPool
   bigip_control.document.as3.SnatTranslation

Read native acceleration profile settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read FastHTTP connection pool limits and traffic acceleration timers with their parent links.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileFasthttp
   bigip_control.model.ltm.ProfileFasthttpLinks
   bigip_control.model.ltm.ProfileTrafficAcceleration
   bigip_control.model.ltm.ProfileTrafficAccelerationLinks

UDP profile settings and timeout drafts
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the profile and its named parent, then preview and qualify a local timeout
draft against a read-only fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileUdp
   bigip_control.model.ltm.ProfileUdpLinks
   bigip_control.model.ltm.ProfileUdpEdit

Read native transport profile settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare configured IP lifetime and SCTP liveness settings with their saved parent profiles.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileIpother
   bigip_control.model.ltm.ProfileIpotherLinks
   bigip_control.model.ltm.ProfileSctp
   bigip_control.model.ltm.ProfileSctpLinks

Native HTTPS and UDP monitor definitions
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the saved probe definitions and follow the HTTPS SSL profile or the UDP
monitor parent.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.MonitorHttps
   bigip_control.model.ltm.MonitorHttpsLinks
   bigip_control.model.ltm.MonitorUdp
   bigip_control.model.ltm.MonitorUdpLinks

Configured BIG-IP DNS monitor fields
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read five monitor definitions from a fixture and check which fields the view
contains.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorHttp
   bigip_control.model.gtm.MonitorHttps
   bigip_control.model.gtm.MonitorHttpsLinks
   bigip_control.model.gtm.MonitorTcp
   bigip_control.model.gtm.MonitorTcpHalfOpen
   bigip_control.model.gtm.MonitorUdp

Configured BIG-IP DNS application probes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect the configured settings for file, mail, directory, news, SIP and SOAP probes.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorFtp
   bigip_control.model.gtm.MonitorImap
   bigip_control.model.gtm.MonitorLdap
   bigip_control.model.gtm.MonitorNntp
   bigip_control.model.gtm.MonitorPop3
   bigip_control.model.gtm.MonitorSip
   bigip_control.model.gtm.MonitorSmtp
   bigip_control.model.gtm.MonitorSoap

Read configured BIG-IP DNS database probes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect four database monitor definitions with the local fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorMssql
   bigip_control.model.gtm.MonitorMysql
   bigip_control.model.gtm.MonitorOracle
   bigip_control.model.gtm.MonitorPostgresql


Read configured BIG-IP DNS network probes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect Gateway ICMP, GTP, SNMP and SNMP Link settings with the local fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorGatewayIcmp
   bigip_control.model.gtm.MonitorGtp
   bigip_control.model.gtm.MonitorSnmp
   bigip_control.model.gtm.MonitorSnmpLink

Read configured BIG-IP and script monitors
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect BIG-IP, BIG-IP Link, External and Scripted monitor settings with the local fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorBigip
   bigip_control.model.gtm.MonitorBigipLink
   bigip_control.model.gtm.MonitorExternal
   bigip_control.model.gtm.MonitorScripted


Read configured BIG-IP DNS service monitors
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect RADIUS, RADIUS Accounting, WAP and WMI monitor settings with the local fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorRadius
   bigip_control.model.gtm.MonitorRadiusAccounting
   bigip_control.model.gtm.MonitorWap
   bigip_control.model.gtm.MonitorWmi

Read configured FirePass and RealServer monitors
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect the configured FirePass limits and RealServer agent fields with the
local fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.gtm.MonitorFirepass
   bigip_control.model.gtm.MonitorRealServer

Read native DNS logging settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a DNS profile's logging selection, then inspect the saved record options and publisher.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.ProfileDnsLogging
   bigip_control.model.ltm.ProfileDnsLoggingLinks

Read a saved DNS query monitor
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the configured query and answer criteria, then follow the parent.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.MonitorDns
   bigip_control.model.ltm.MonitorDnsLinks

Read a saved external monitor and its file links
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the configured monitor, its file metadata and its optional CA reference.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.ltm.MonitorExternal
   bigip_control.model.ltm.MonitorExternalLinks
   bigip_control.model.sys.FileExternalMonitor
   bigip_control.model.sys.FileExternalMonitorLinks

Read saved logging filters and destinations
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a filter's publisher and follow a remote destination to its collector pool.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.sys.LogConfigFilter
   bigip_control.model.sys.LogConfigFilterLinks
   bigip_control.model.sys.LogConfigPublisher
   bigip_control.model.sys.LogConfigDestinationRemoteSyslog
   bigip_control.model.sys.LogConfigDestinationRemoteSyslogLinks
   bigip_control.model.sys.LogConfigDestinationRemoteHighSpeedLog
   bigip_control.model.sys.LogConfigDestinationRemoteHighSpeedLogLinks

Read saved system logging and rotation settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use the native kind and an empty path for each device-wide settings object.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.sys.Syslog
   bigip_control.model.sys.LogRotate

Read saved software images and boot volume states
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read image metadata and select separate boot volumes by name.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.sys.SoftwareImage
   bigip_control.model.sys.SoftwareVolume

Read saved SSH and HTTPS management settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read each device-wide settings object by kind with an empty path.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.sys.Sshd
   bigip_control.model.sys.Httpd

Follow saved network attachment references
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow self IP, VLAN and trunk references into their own native objects.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.SelfLinks
   bigip_control.model.net.VlanLinks
   bigip_control.model.net.TrunkLinks
   bigip_control.model.auth.Partition
   bigip_control.model.sys.ApplicationService

Follow saved static route attachment references
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a route through a VLAN group and one through a gateway pool.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.RouteLinks
   bigip_control.model.net.VlanGroup
   bigip_control.model.net.VlanGroupLinks

Follow a saved VXLAN tunnel profile
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a tunnel's endpoints and follow the profile and its defaults parent.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.TunnelsTunnel
   bigip_control.model.net.TunnelsTunnelLinks
   bigip_control.model.net.TunnelsVxlan
   bigip_control.model.net.TunnelsVxlanLinks

Preview a tunnel description draft
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use separate drafts to compare set and clear against the same archive baseline.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.TunnelsTunnelEdit

Compare saved tunnel profile settings and parents
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a GENEVE, GRE or IP-in-IP profile and follow its named parent.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.TunnelsGeneve
   bigip_control.model.net.TunnelsGeneveLinks
   bigip_control.model.net.TunnelsGre
   bigip_control.model.net.TunnelsGreLinks
   bigip_control.model.net.TunnelsIpip
   bigip_control.model.net.TunnelsIpipLinks

Onboarding system services and native projections
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read system, management name and time services, and application DNS resolver
settings from a complete onboarding document.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.System
   bigip_control.document.onboarding.Dns
   bigip_control.document.onboarding.Ntp
   bigip_control.document.onboarding.DnsResolver
   bigip_control.document.onboarding.DnsResolverForwardZones
   bigip_control.model.sys.GlobalSettings
   bigip_control.model.sys.SoftwareUpdate
   bigip_control.model.net.DnsResolver
   bigip_control.model.net.DnsResolverLinks

Onboarding ConfigSync and failover settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read a named device group and the declared device-scoped sync and failover
endpoints.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.DeviceGroup
   bigip_control.document.onboarding.ConfigSync
   bigip_control.document.onboarding.FailoverUnicast
   bigip_control.document.onboarding.FailoverUnicastAddressPorts
   bigip_control.document.onboarding.FailoverMulticast

Read declared and saved mirroring settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read declared addresses and compare them with a separate saved observation.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.MirrorIp
   bigip_control.model.sys.StateMirroring

Read declared traffic group failback and MAC source
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read configured peer order, failback delay and a MAC source interface.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.TrafficGroup
   bigip_control.document.onboarding.MacMasquerade
   bigip_control.document.onboarding.MacMasqueradeSource
   bigip_control.model.cm.TrafficGroupLinks

Read declared trunk and tunnel attachments
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read declared network attachments and the fields supplied in their native projections.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.Trunk
   bigip_control.document.onboarding.Tunnel
   bigip_control.document.onboarding.TunnelVxlan
   bigip_control.document.onboarding.TunnelGre

Read declared security analytics collection settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the collection flags, their nested sections and the native publisher reference.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.SecurityAnalytics
   bigip_control.document.onboarding.SecurityAnalyticsAclRules
   bigip_control.document.onboarding.SecurityAnalyticsDns
   bigip_control.document.onboarding.SecurityAnalyticsDosL2L4
   bigip_control.document.onboarding.SecurityAnalyticsL3L4Errors
   bigip_control.model.security.AnalyticsSettings
   bigip_control.model.security.AnalyticsSettingsLinks

Read declared management IP firewall rules
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read declared rules, follow local list references and inspect their native projection.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.ManagementIpFirewall
   bigip_control.document.onboarding.ManagementIpFirewallRules
   bigip_control.document.onboarding.FirewallRuleEnd
   bigip_control.document.onboarding.FirewallAddressList
   bigip_control.document.onboarding.FirewallPortList
   bigip_control.model.security.FirewallManagementIpRules
   bigip_control.model.security.FirewallManagementIpRulesRules

Read declared SSH and HTTPS management settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare explicit declaration values with defaults and the native projection.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.Sshd
   bigip_control.document.onboarding.Httpd

DO management access and handoff evidence
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the proposed local, LDAP and RADIUS configurations and review separately
observed evidence for an access handoff.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.Authentication
   bigip_control.document.onboarding.AuthenticationLocal
   bigip_control.document.onboarding.AuthenticationWithLdap
   bigip_control.document.onboarding.AuthenticationLdap
   bigip_control.document.onboarding.AuthenticationLdapSslCaCert
   bigip_control.document.onboarding.CertificateSource
   bigip_control.document.onboarding.AuthenticationRemoteUsersDefaults
   bigip_control.document.onboarding.AuthenticationWithRadius
   bigip_control.document.onboarding.AuthenticationRadius
   bigip_control.document.onboarding.AuthenticationRadiusServers
   bigip_control.document.onboarding.RadiusServer
   bigip_control.document.onboarding.RemoteAuthRole
   bigip_control.document.onboarding.PasswordPolicy

Follow declared route map prefix matches
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read numbered entries and follow their prefix matches before inspecting the native projection.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.RouteMap
   bigip_control.document.onboarding.RouteMapEntries
   bigip_control.document.onboarding.RouteMapEntriesMatch
   bigip_control.document.onboarding.RouteMapFamilyMatch
   bigip_control.document.onboarding.RouteMapPrefixMatch
   bigip_control.document.onboarding.RoutingPrefixList
   bigip_control.document.onboarding.RoutingPrefixListEntries
   bigip_control.model.net.RoutingRouteMap
   bigip_control.model.net.RoutingRouteMapEntry
   bigip_control.model.net.RoutingRouteMapLinks

Read declared routing access lists and AS-path filters
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare the declared rules with the values available in the local native projections.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.RoutingAccessList
   bigip_control.document.onboarding.RoutingAccessListEntries
   bigip_control.document.onboarding.RoutingAsPath
   bigip_control.document.onboarding.RoutingAsPathEntries
   bigip_control.model.net.RoutingAccessList
   bigip_control.model.net.RoutingAccessListLinks
   bigip_control.model.net.RoutingAccessListEntry
   bigip_control.model.net.RoutingAsPath
   bigip_control.model.net.RoutingAsPathEntry

Read declared and projected BGP settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read the requested router settings, address families, redistributed routes and restart timers.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.RoutingBgp
   bigip_control.document.onboarding.RoutingBgpAddressFamilies
   bigip_control.document.onboarding.RoutingBgpAddressFamiliesRedistributionList
   bigip_control.document.onboarding.RoutingBgpGracefulRestart
   bigip_control.model.net.RoutingBgp
   bigip_control.model.net.RoutingBgpLinks

Read declared and projected BGP peer settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow a declared neighbour to its peer group and inspect the native records.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.RoutingBgpNeighbors
   bigip_control.document.onboarding.RoutingBgpNeighborsAddressFamilies
   bigip_control.document.onboarding.RoutingBgpPeerGroups
   bigip_control.document.onboarding.RoutingBgpPeerGroupsAddressFamilies
   bigip_control.document.onboarding.RoutingBgpPeerGroupsAddressFamiliesRouteMap
   bigip_control.model.net.RoutingBgpNeighbor
   bigip_control.model.net.RoutingBgpPeerGroup

Read declared DNS data centres and servers
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow a declared data centre and compare device and virtual server settings with their native projection.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.GslbDataCenter
   bigip_control.document.onboarding.GslbServer
   bigip_control.document.onboarding.GslbServerDevices
   bigip_control.document.onboarding.GslbServerVirtualServers

Read declared DNS prober pools and global settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Read prober membership and inspect the separate DNS synchronisation settings.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.GslbProberPool
   bigip_control.document.onboarding.GslbProberPoolMembers
   bigip_control.document.onboarding.GslbGlobals
   bigip_control.document.onboarding.GslbGlobalsGeneral
   bigip_control.model.gtm.GlobalSettingsGeneral

Read declared DNS monitor variants
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Select the declared monitor type and inspect its stored requests, settings or timing.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.GslbMonitor
   bigip_control.document.onboarding.GslbMonitorGatewayIcmp
   bigip_control.document.onboarding.GslbMonitorHttp
   bigip_control.document.onboarding.GslbMonitorHttps
   bigip_control.document.onboarding.GslbMonitorTcp
   bigip_control.document.onboarding.GslbMonitorUdp

Read declared network lists and firewall policy rules
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow source list references and check the values available in the local native projections.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.NetAddressList
   bigip_control.document.onboarding.NetPortList
   bigip_control.document.onboarding.FirewallPolicy
   bigip_control.document.onboarding.FirewallPolicyRules
   bigip_control.document.onboarding.FirewallPolicyRulesSource
   bigip_control.model.net.AddressList
   bigip_control.model.net.PortList

Read declared GENEVE and TCP-forward tunnels
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Select the variant and inspect configured endpoints, keys and Path MTU discovery.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.TunnelGeneve
   bigip_control.document.onboarding.TunnelTcpForward

Read onboarding envelope controls and response metadata
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Inspect request fields, a local projection and the typed result in a separate response fixture.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.Do
   bigip_control.document.onboarding.DeviceControls
   bigip_control.document.onboarding.DeviceResult

Read declared and saved traffic controls
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare requested values with a native projection and a separate saved archive.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.TrafficControl
   bigip_control.model.ltm.GlobalSettingsTrafficControl

Read onboarding management and module settings
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Compare the declaration inputs with their local native projections.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.onboarding.ManagementIp
   bigip_control.document.onboarding.ManagementRoute
   bigip_control.document.onboarding.Provision
   bigip_control.model.sys.Provision

Read named AS3 address discovery
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Follow a member's reference to a named static or FQDN discovery block.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.document.as3.AddressDiscovery
   bigip_control.document.as3.AddressDiscoveryStatic
   bigip_control.document.as3.AddressDiscoveryStaticServers
   bigip_control.document.as3.AddressDiscoveryFqdn

Generated model implementation
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

The generated observation and draft classes share these implementation bases.
For program code, use the public types that a view or transaction returns.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model._kinds.Object
   bigip_control.model._kinds.Edit

.. toctree::
   :maxdepth: 1

   api/bigip_control.model._kinds.Link
