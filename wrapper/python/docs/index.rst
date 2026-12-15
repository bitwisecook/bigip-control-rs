BIG-IP Python bindings
======================

The Python package provides typed BIG-IP object views, estate transactions
and staged application rollout plans.

- Use :class:`f5orchestrator.adaptor.Adaptor` with a REST, tmsh or archive
  driver to read objects and follow their links.
- Use :class:`f5orchestrator.estate.Estate` to preview a manifest, check it
  against the target, and deploy to a fixture.
- Use :func:`f5orchestrator.application.plan` to plan blue/green and canary
  stages over the estate's traffic topology.

Run this example with a path to an SCF and the full path of a virtual server:

.. code-block:: python

   import sys
   from f5orchestrator.adaptor import Adaptor
   from f5orchestrator.drivers import SCF

   appliance = Adaptor(driver=SCF(sys.argv[1]), authority="east")
   virtual = appliance.virtual_server(sys.argv[2])
   print(virtual.destination.address)
   if (pool := virtual.pool) is not None:
       print(pool.partition, pool.folder)
       for member in pool.named_members:
           if (endpoint := member.endpoint) is not None:
               print(member.name, endpoint.address, endpoint.route_domain, endpoint.port)

The `Adaptor, estate and application walkthrough`_ shows how to pass typed
objects through the layers. See the `iRule profiling examples`_ for
source-mapped disassembly and instruction counts.

BIG-IP catalogue
----------------

The catalogue pairs each available Python call with the BIG-IP route or
command, its parameters and runnable examples.

- `iControl REST routes`_
- `tmsh topics`_
- `Managed object examples`_

`Python management guide`_ · `All language manuals`_

API reference
-------------

Configuration graph and fixtures
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.Endpoint
   f5orchestrator.FixtureRollout
   f5orchestrator.Graph
   f5orchestrator.GraphObject
   f5orchestrator.ManagedObjectId
   f5orchestrator.Pool
   f5orchestrator.PoolLink
   f5orchestrator.PoolMember
   f5orchestrator.PoolMonitorMode
   f5orchestrator.PoolMonitorPolicy
   f5orchestrator.RolloutMode
   f5orchestrator.RolloutOutcome
   f5orchestrator.TrafficWeights
   f5orchestrator.UnresolvedReferenceError
   f5orchestrator.VirtualServer
   f5orchestrator.WriteReceipt
   f5orchestrator.invoke

Drivers
~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.drivers.IControlRest
   f5orchestrator.drivers.SSH
   f5orchestrator.drivers.TMSH
   f5orchestrator.drivers.SCF
   f5orchestrator.drivers.UCS
   f5orchestrator.drivers.QKView

Read a topology snapshot
~~~~~~~~~~~~~~~~~~~~~~~~

Use the complete example with an SCF, UCS or QKView containing a virtual
server, its pool and monitor, an iRule and a BIG-IP DNS Wide IP. The program
reads the fields available in the snapshot. It uses no appliance connection.

.. code-block:: sh

   python wrapper/examples/python_archive.py scf wrapper/examples/archive-objects.scf

Pass ``ucs`` or ``qkview`` and your snapshot path to select another format.
An optional third argument sets the partition and folder. The sample uses
``/Tenant/App``.

.. literalinclude:: examples/python_archive.py
   :language: python

Preview a REST request target
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use :func:`f5orchestrator.rest.request_target` with a v21 template,
unescaped path parameters and a query mapping. No appliance connection
is needed. The example prints the encoded target for a pool member.

.. code-block:: sh

   python wrapper/examples/python_rest_target.py

.. literalinclude:: examples/python_rest_target.py
   :language: python

Managed adaptor and objects
~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.adaptor.Adaptor
   f5orchestrator.adaptor.ManagedObject
   f5orchestrator.adaptor.ManagedVirtualServer
   f5orchestrator.adaptor.VirtualConfiguration
   f5orchestrator.adaptor.ManagedPool
   f5orchestrator.adaptor.ManagedPoolMember
   f5orchestrator.adaptor.PoolConfiguration
   f5orchestrator.adaptor.ObjectLink
   f5orchestrator.model.ObjectPath
   f5orchestrator.model.Folder
   f5orchestrator.model.Partition
   f5orchestrator.adaptor.ManagedRule
   f5orchestrator.adaptor.ManagedMonitor
   f5orchestrator.adaptor.MonitorTiming
   f5orchestrator.adaptor.ManagedDnsPool
   f5orchestrator.adaptor.ManagedWideIp
   f5orchestrator.adaptor.ProjectionUnavailableError
   f5orchestrator.adaptor.DriverError
   f5orchestrator.adaptor.ObjectId
   f5orchestrator.adaptor.ObjectKind
   f5orchestrator.adaptor.Observation
   f5orchestrator.adaptor.ObservationState
   f5orchestrator.adaptor.MonitorPolicy
   f5orchestrator.adaptor.parse_monitor_policy

Parse a pool monitor policy
~~~~~~~~~~~~~~~~~~~~~~~~~~~

With the Python package installed, run
``python wrapper/examples/python_monitor_policy.py``. Pass a quoted tmsh
monitor expression as the first argument to inspect your own policy.

.. literalinclude:: examples/python_monitor_policy.py
   :language: python

iControl REST client
~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.rest.request_target
   f5orchestrator.rest.RestClient
   f5orchestrator.rest.Route
   f5orchestrator.rest.Response

Estate preview and deployment
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.estate.Estate
   f5orchestrator.estate.EstatePreview
   f5orchestrator.estate.PlannedChange
   f5orchestrator.estate.DeploymentBlocker
   f5orchestrator.estate.DeploymentCheck
   f5orchestrator.estate.FixtureBackend
   f5orchestrator.estate.check_deployment
   f5orchestrator.estate.deploy
   f5orchestrator.estate.Authority
   f5orchestrator.estate.DesiredObject
   f5orchestrator.estate.PoolMemberSpec
   f5orchestrator.estate.PoolConfiguration
   f5orchestrator.estate.ListenerConfiguration
   f5orchestrator.estate.MonitorConfiguration
   f5orchestrator.estate.DNSConfiguration
   f5orchestrator.estate.RuleConfiguration
   f5orchestrator.estate.Manifest
   f5orchestrator.estate.Site
   f5orchestrator.estate.preview
   f5orchestrator.estate.ConnectedPreview
   f5orchestrator.estate.FixtureWrite
   f5orchestrator.estate.ObservedObject
   f5orchestrator.estate.PreviewStep
   f5orchestrator.estate.ReadFailure
   f5orchestrator.estate.RESTResponse
   f5orchestrator.estate.RehearsalResult
   f5orchestrator.estate.preview_with_drivers
   f5orchestrator.estate.rehearse
   f5orchestrator.estate.inspect_rest

Rehearse a failed DNS publication
^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

With the Python package installed, run
``python wrapper/examples/python_estate.py rollback docs/design/f5/examples/checkout-rehearsal.json``
from the repository root. The fixture refuses publication at the DNS
authority after the LTM changes and checks that compensation completes.
A receipt's :class:`f5orchestrator.ManagedObjectId` provides its name, kind
and partition. When the authority supplied a qualified name, its path is a
:class:`f5orchestrator.model.ObjectPath` with folder and partition access.

.. image:: examples/python-estate.svg
   :alt: Python fixture deployment with reverse-order compensation across DNS and LTM.

.. literalinclude:: examples/python_estate.py
   :language: python

Application rollouts
~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.application.BlueGreen
   f5orchestrator.application.Canary
   f5orchestrator.application.Ingress
   f5orchestrator.application.Release
   f5orchestrator.application.TrafficAllocation
   f5orchestrator.application.WeightedTarget
   f5orchestrator.application.StageStep
   f5orchestrator.application.ReleasePlan
   f5orchestrator.application.ReleaseStage
   f5orchestrator.application.plan
   f5orchestrator.application.rehearse

Plan a two-site canary
^^^^^^^^^^^^^^^^^^^^^^

From the repository root, run
``python wrapper/examples/python_estate.py release docs/design/f5/examples/checkout-two-site-release.json``.
The example prints each stage and the typed plan's before and after allocations.

.. image:: examples/python-canary.svg
   :alt: Python plans an east canary at 500 basis points followed by promotion at both sites.

.. literalinclude:: examples/python_estate.py
   :language: python

iRule profiling
~~~~~~~~~~~~~~~

Pass the original UTF-8 stats response body and the rule path to
:func:`f5orchestrator.profile.parse_timing`. This offline example accepts
the rule path and a JSON filename. The values it prints are the event,
execution count, minimum cycles and abort count. A missing counter prints
as a dash.

.. literalinclude:: examples/python_timing.py
   :language: python

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified rule path to the following program. The adaptor verifies the device
around the read and returns it in the sample.

.. literalinclude:: examples/python_sample_timing.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.profile.BytecodeRecord
   f5orchestrator.profile.Bytecode
   f5orchestrator.profile.Capture
   f5orchestrator.profile.Frame
   f5orchestrator.profile.OpcodeOccurrence
   f5orchestrator.profile.StackCount
   f5orchestrator.profile.SourceRange
   f5orchestrator.profile.Operand
   f5orchestrator.profile.Instruction
   f5orchestrator.profile.BasicBlock
   f5orchestrator.profile.FlowEdge
   f5orchestrator.profile.ControlFlow
   f5orchestrator.profile.Disassembly
   f5orchestrator.profile.Replay
   f5orchestrator.profile.EventTiming
   f5orchestrator.profile.RuleTiming
   f5orchestrator.profile.DeviceIdentity
   f5orchestrator.profile.TimingSample
   f5orchestrator.profile.parse_timing
   f5orchestrator.profile.replay
   f5orchestrator.profile.disassemble

Connection table
~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
listener port to this example. The adaptor returns native :mod:`ipaddress`
objects and separates the appliance-relative counters for the two legs.

.. literalinclude:: examples/python_sample_connections.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.connections.ConnectionEndpoint
   f5orchestrator.connections.LegCounters
   f5orchestrator.connections.Connection
   f5orchestrator.connections.ConnectionTable
   f5orchestrator.connections.ConnectionSample

Read a pool's configured members
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified pool path to this example. The REST adaptor verifies the complete
collection before returning named members. An unresolved member keeps its
name and has no endpoint.

Pass ``--with-monitor`` to read both fields together.
:meth:`~f5orchestrator.adaptor.ManagedPool.read_configuration` returns the
typed members, monitor policy and observation revision. A change to the pool
generation or policy during the REST read makes the configuration unavailable.

.. literalinclude:: examples/python_pool_members.py
   :language: python

Read TCP monitor timing
~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified monitor path to the script. It prints the interval and timeout in
seconds, followed by the revision.

.. literalinclude:: examples/python_monitor_timing.py
   :language: python

Read a virtual server's configuration
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified virtual server path to the script.
:meth:`~f5orchestrator.adaptor.ManagedVirtualServer.read_configuration`
returns a typed listener endpoint, an optional pool and an ordered tuple of
iRule handles. The readback reports the revision they share. A driver that
cannot supply all the fields raises
:class:`~f5orchestrator.adaptor.ProjectionUnavailableError`.

Pass ``--tmsh`` to select the tmsh carrier over the HTTPS connection.
The destination and object links use the same readback type.

.. literalinclude:: examples/python_virtual_configuration.py
   :language: python

Follow linked objects and plan changes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:meth:`~f5orchestrator.adaptor.Adaptor.load` reads linked objects into a view
that never changes. Every object links to the others it uses, and ``used_by``
gives what uses it. A draft holds changes to a view, and
:meth:`~f5orchestrator.objects.Draft.plan` puts them in a safe order. Nothing
here writes to a device.

A rename reaches every user of the object. An object that is in use cannot be
deleted, and the refusal lists its users. A live device never proves that an
object is unused, so plan deletions from a UCS archive or the whole
configuration as text.

.. literalinclude:: examples/python_objects.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   f5orchestrator.objects.View
   f5orchestrator.objects.Draft
   f5orchestrator.objects.BigipObject
   f5orchestrator.objects.ObjectRef
   f5orchestrator.objects.LinkError
   f5orchestrator.objects.LinkState
   f5orchestrator.objects.Uses
   f5orchestrator.objects.Refusal
   f5orchestrator.objects.Plan
   f5orchestrator.ltm.Virtual
   f5orchestrator.ltm.Pool
   f5orchestrator.ltm.PoolMember
   f5orchestrator.ltm.Node
   f5orchestrator.ltm.Rule
   f5orchestrator.addresses.IPv4Destination
   f5orchestrator.addresses.IPv6Destination
