BIG-IP Python bindings
======================

The Python package provides typed BIG-IP object views, estate transactions
and staged application rollout plans.

- Use :class:`bigip_control.adaptor.Adaptor` with a REST, tmsh or archive
  driver to read objects and follow their links.
- Use :class:`bigip_control.estate.Estate` to preview a manifest, check it
  against the target, and deploy to a fixture.
- Use :func:`bigip_control.application.plan` to plan blue/green and canary
  stages over the estate's traffic topology.

Run this example with a path to an SCF and the full path of a virtual server:

.. code-block:: python

   import sys
   from bigip_control.adaptor import Adaptor
   from bigip_control.drivers import SCF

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

   bigip_control.Endpoint
   bigip_control.FixtureRollout
   bigip_control.Graph
   bigip_control.GraphObject
   bigip_control.ManagedObjectId
   bigip_control.Pool
   bigip_control.PoolLink
   bigip_control.PoolMember
   bigip_control.PoolMonitorMode
   bigip_control.PoolMonitorPolicy
   bigip_control.RolloutMode
   bigip_control.RolloutOutcome
   bigip_control.TrafficWeights
   bigip_control.UnresolvedReferenceError
   bigip_control.VirtualServer
   bigip_control.WriteReceipt
   bigip_control.invoke

Drivers
~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.drivers.IControlRest
   bigip_control.drivers.SSH
   bigip_control.drivers.TMSH
   bigip_control.drivers.SCF
   bigip_control.drivers.UCS
   bigip_control.drivers.QKView

Read a topology snapshot
~~~~~~~~~~~~~~~~~~~~~~~~

Use the complete example with an SCF, UCS or QKView containing a virtual
server, its pool and monitor, an iRule and a BIG-IP DNS Wide IP. The program
reads the fields available in the snapshot. It uses no appliance connection.

.. code-block:: sh

   python bindings/python/examples/archive.py scf fixtures/archive-objects.scf

Pass ``ucs`` or ``qkview`` and your snapshot path to select another format.
An optional third argument sets the partition and folder. The sample uses
``/Tenant/App``.

.. literalinclude:: examples/archive.py
   :language: python

Preview a REST request target
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Use :func:`bigip_control.rest.request_target` with a v21 template,
unescaped path parameters and a query mapping. No appliance connection
is needed. The example prints the encoded target for a pool member.

.. code-block:: sh

   python bindings/python/examples/rest_target.py

.. literalinclude:: examples/rest_target.py
   :language: python

Managed adaptor and objects
~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.adaptor.Adaptor
   bigip_control.adaptor.ManagedObject
   bigip_control.adaptor.ManagedVirtualServer
   bigip_control.adaptor.VirtualConfiguration
   bigip_control.adaptor.ManagedPool
   bigip_control.adaptor.ManagedPoolMember
   bigip_control.adaptor.PoolConfiguration
   bigip_control.adaptor.ObjectLink
   bigip_control.model.ObjectPath
   bigip_control.model.Folder
   bigip_control.model.Partition
   bigip_control.adaptor.ManagedRule
   bigip_control.adaptor.ManagedMonitor
   bigip_control.adaptor.MonitorTiming
   bigip_control.adaptor.ManagedDnsPool
   bigip_control.adaptor.ManagedWideIp
   bigip_control.adaptor.ProjectionUnavailableError
   bigip_control.adaptor.DriverError
   bigip_control.adaptor.ObjectId
   bigip_control.adaptor.ObjectKind
   bigip_control.adaptor.Observation
   bigip_control.adaptor.ObservationState
   bigip_control.adaptor.MonitorPolicy
   bigip_control.adaptor.parse_monitor_policy

Parse a pool monitor policy
~~~~~~~~~~~~~~~~~~~~~~~~~~~

With the Python package installed, run
``python bindings/python/examples/monitor_policy.py``. Pass a quoted tmsh
monitor expression as the first argument to inspect your own policy.

.. literalinclude:: examples/monitor_policy.py
   :language: python

iControl REST client
~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.rest.request_target
   bigip_control.rest.RestClient
   bigip_control.rest.Route
   bigip_control.rest.Response

Estate preview and deployment
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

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
   bigip_control.estate.Site
   bigip_control.estate.preview
   bigip_control.estate.ConnectedPreview
   bigip_control.estate.FixtureWrite
   bigip_control.estate.ObservedObject
   bigip_control.estate.PreviewStep
   bigip_control.estate.ReadFailure
   bigip_control.estate.RESTResponse
   bigip_control.estate.RehearsalResult
   bigip_control.estate.preview_with_drivers
   bigip_control.estate.rehearse
   bigip_control.estate.inspect_rest

Rehearse a failed DNS publication
^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

With the Python package installed, run
``python bindings/python/examples/estate.py rollback fixtures/estate/checkout-rehearsal.json``
from the repository root. The fixture refuses publication at the DNS
authority after the LTM changes and checks that compensation completes.
A receipt's :class:`bigip_control.ManagedObjectId` provides its name, kind
and partition. When the authority supplied a qualified name, its path is a
:class:`bigip_control.model.ObjectPath` with folder and partition access.

.. image:: examples/estate.svg
   :alt: Python fixture deployment with reverse-order compensation across DNS and LTM.

.. literalinclude:: examples/estate.py
   :language: python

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
   bigip_control.application.rehearse

Plan a two-site canary
^^^^^^^^^^^^^^^^^^^^^^

From the repository root, run
``python bindings/python/examples/estate.py release fixtures/estate/checkout-two-site-release.json``.
The example prints each stage and the typed plan's before and after allocations.

.. image:: examples/canary.svg
   :alt: Python plans an east canary at 500 basis points followed by promotion at both sites.

.. literalinclude:: examples/estate.py
   :language: python

iRule profiling
~~~~~~~~~~~~~~~

Pass the original UTF-8 stats response body and the rule path to
:func:`bigip_control.profile.parse_timing`. This offline example accepts
the rule path and a JSON filename. The values it prints are the event,
execution count, minimum cycles and abort count. A missing counter prints
as a dash.

.. literalinclude:: examples/timing.py
   :language: python

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified rule path to the following program. The adaptor verifies the device
around the read and returns it in the sample.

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
   bigip_control.profile.replay
   bigip_control.profile.disassemble

Connection table
~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
listener port to this example. The adaptor returns native :mod:`ipaddress`
objects and separates the appliance-relative counters for the two legs.

.. literalinclude:: examples/sample_connections.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.connections.ConnectionEndpoint
   bigip_control.connections.LegCounters
   bigip_control.connections.Connection
   bigip_control.connections.ConnectionTable
   bigip_control.connections.ConnectionSample

Read a pool's configured members
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified pool path to this example. The REST adaptor verifies the complete
collection before returning named members. An unresolved member keeps its
name and has no endpoint.

Pass ``--with-monitor`` to read both fields together.
:meth:`~bigip_control.adaptor.ManagedPool.read_configuration` returns the
typed members, monitor policy and observation revision. A change to the pool
generation or policy during the REST read makes the configuration unavailable.

.. literalinclude:: examples/pool_members.py
   :language: python

Read TCP monitor timing
~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified monitor path to the script. It prints the interval and timeout in
seconds, followed by the revision.

.. literalinclude:: examples/monitor_timing.py
   :language: python

Read a virtual server's configuration
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``, then pass the
qualified virtual server path to the script.
:meth:`~bigip_control.adaptor.ManagedVirtualServer.read_configuration`
returns a typed listener endpoint, an optional pool and an ordered tuple of
iRule handles. The readback reports the revision they share. A driver that
cannot supply all the fields raises
:class:`~bigip_control.adaptor.ProjectionUnavailableError`.

Pass ``--tmsh`` to select the tmsh carrier over the HTTPS connection.
The destination and object links use the same readback type.

.. literalinclude:: examples/virtual_configuration.py
   :language: python

Follow linked objects and plan changes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:meth:`~bigip_control.adaptor.Adaptor.load` reads linked objects into a view
that never changes. Every object links to the others it uses, and ``used_by``
gives what uses it. A draft holds changes to a view, and
:meth:`~bigip_control.objects.Draft.plan` puts them in a safe order. Nothing
here writes to a device.

A rename reaches every user of the object. An object that is in use cannot be
deleted, and the refusal lists its users. A live device never proves that an
object is unused, so plan deletions from a UCS archive or the whole
configuration as text.

.. literalinclude:: examples/objects.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.objects.View
   bigip_control.objects.Draft
   bigip_control.objects.BigipObject
   bigip_control.objects.ObjectRef
   bigip_control.objects.LinkError
   bigip_control.objects.LinkState
   bigip_control.objects.Uses
   bigip_control.objects.Refusal
   bigip_control.objects.Plan
   bigip_control.ltm.Virtual
   bigip_control.ltm.Pool
   bigip_control.ltm.PoolMember
   bigip_control.ltm.Node
   bigip_control.ltm.Rule
   bigip_control.addresses.IPv4Destination
   bigip_control.addresses.IPv6Destination
