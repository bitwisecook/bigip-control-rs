BIG-IP Python bindings
======================

The Python package gives typed views of BIG-IP objects, estate transactions and
application rollout plans in stages.

- :class:`bigip_control.adaptor.Adaptor` reads objects and follows their links
  through a REST, tmsh or archive driver.
- :class:`bigip_control.estate.Estate` previews a manifest, compares it with the
  target and deploys it to a fixture.
- :func:`bigip_control.application.plan` plans blue/green and canary stages on
  the traffic topology of an estate.

Run this example with the path of an SCF and the full path of a virtual server:

.. code-block:: python

   import sys
   from bigip_control import Adaptor, ArchiveDriver, Connection

   with Adaptor.open({"east": ArchiveDriver(Connection.file(sys.argv[1]))}) as adaptor:
       device = adaptor.device("east")
       key = device.key("ltm/virtual", sys.argv[2])
       view = device.load(keys=[key])
       virtual = view.get(key)
       if virtual is not None and virtual.presence == "present":
           print(virtual.field("destination").value)
           pool_path = virtual.field("default-pool").value
           if isinstance(pool_path, str):
               pool_key = device.key("ltm/pool", pool_path)
               pool = device.load(keys=[pool_key]).get(pool_key)
               if pool is not None and pool.presence == "present":
                   print(pool_path, pool.field("members").value)


The `Adaptor, estate and application walkthrough`_ shows how to pass typed
objects through the layers. The `iRule profiling examples`_ show disassembly with
source locations, and instruction counts.

BIG-IP catalogue
----------------

The catalogue gives each available Python call with its BIG-IP route or command,
its parameters and examples.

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

   bigip_control.ArchiveDriver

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

Preview a REST request target
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:func:`bigip_control.driver.rest.request_target` encodes a v21 route template, the path
parameters and a query mapping. Do not escape the parameters. The function opens
no connection. The example prints the encoded target of a pool member.

.. code-block:: sh

   python bindings/python/examples/driver/rest_target.py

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
   bigip_control.adaptor.VirtualReadback
   bigip_control.adaptor.ManagedPool
   bigip_control.adaptor.ManagedPoolMember
   bigip_control.adaptor.PoolReadback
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
   bigip_control.adaptor.Observation
   bigip_control.adaptor.ObservationState
   bigip_control.adaptor.MonitorPolicy
   bigip_control.adaptor.parse_monitor_policy

Parse a pool monitor policy
~~~~~~~~~~~~~~~~~~~~~~~~~~~

Install the Python package. Then run
``python bindings/python/examples/adaptor/monitor_policy.py``. To parse your own policy,
pass a quoted tmsh monitor expression as the first argument.

.. literalinclude:: examples/monitor_policy.py
   :language: python

iControl REST client
~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.driver.rest.request_target
   bigip_control.driver.rest.RestClient
   bigip_control.driver.rest.Route
   bigip_control.driver.rest.Response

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
   bigip_control.estate.ServingPath
   bigip_control.estate.preview
   bigip_control.estate.ConnectedPreview
   bigip_control.estate.FixtureWrite
   bigip_control.estate.ObservedObject
   bigip_control.estate.PreviewStep
   bigip_control.estate.ReadDiagnostic
   bigip_control.estate.RESTResponse
   bigip_control.estate.RehearsalResult
   bigip_control.estate.preview_with_drivers
   bigip_control.estate.rehearse
   bigip_control.estate.inspect_rest

Rehearse a failed DNS publication
^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

Install the Python package. Then run
``python bindings/python/examples/estate/estate.py rollback fixtures/estate/checkout-rehearsal.json``
from the repository root. The fixture refuses the publication at the DNS
authority after the LTM changes. The script makes sure that the compensation is
complete. Each :class:`bigip_control.estate.FixtureWrite` holds the
:class:`bigip_control.adaptor.ObjectId` of its object, with the name, kind and
partition. If the authority supplied a qualified name, the path is a
:class:`bigip_control.model.ObjectPath` with a folder and a partition.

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
``python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json``.
The example prints each stage, with its allocations before and after the change.

.. image:: examples/canary.svg
   :alt: Python plans an east canary at 500 basis points followed by promotion at both sites.

.. literalinclude:: examples/estate.py
   :language: python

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
qualified rule path to the program below. The adaptor compares the device identity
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
   bigip_control.profile.replay
   bigip_control.profile.disassemble

Connection table
~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
listener port to this example. The adaptor returns native :mod:`ipaddress`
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

Plan a declared application
~~~~~~~~~~~~~~~~~~~~~~~~~~~

The Declarative API of BIG-IP 21.1 holds all the objects of one application in
one declaration. :func:`bigip_control.driver.declared.plan` compares two declarations
and opens no connection. :meth:`~bigip_control.adaptor.Adaptor.check_declared`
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
   bigip_control.driver.declared.compare
   bigip_control.driver.declared.ComparedApplication
   bigip_control.driver.declared.rehearse
   bigip_control.driver.declared.Fault

Use any tmsh component
~~~~~~~~~~~~~~~~~~~~~~

:meth:`Adaptor.tmsh <bigip_control.adaptor.Adaptor.tmsh>` reads any component, and a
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
   bigip_control.secret.SecretValue
   bigip_control.secret.SecretError
   bigip_control.secret.SecretReason
   bigip_control.estate.secrets

Read a pool's configured members
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the
qualified pool path to this example. The REST adaptor makes sure that the
collection is complete before it returns named members. An unresolved member has
a name but no endpoint.

To read the members and the monitor policy together, pass ``--with-monitor``.
:meth:`~bigip_control.adaptor.ManagedPool.read_configuration` returns the typed
members, the monitor policy and the revision of the observation. If the pool
generation or the policy changes during the REST read, the configuration is not
available.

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
qualified path of the virtual server to the script.
:meth:`~bigip_control.adaptor.ManagedVirtualServer.read_configuration`
returns a typed listener endpoint, an optional pool and an ordered tuple of
iRule handles. All the values have the same revision. If the driver cannot
supply all the fields, the method raises
:class:`~bigip_control.adaptor.ProjectionUnavailableError`.

To read through tmsh on the HTTPS connection, pass ``--tmsh``. The result has the
same type.

.. literalinclude:: examples/virtual_configuration.py
   :language: python

Follow linked objects and plan changes
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:meth:`~bigip_control.adaptor.Adaptor.load` reads linked objects into an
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
   bigip_control.model.objects.BigipObject
   bigip_control.model.objects.ObjectRef
   bigip_control.model.objects.LinkError
   bigip_control.model.objects.LinkState
   bigip_control.model.objects.Uses
   bigip_control.model.objects.Refusal
   bigip_control.model.objects.Plan
   bigip_control.model.ltm.Virtual
   bigip_control.model.ltm.VirtualEdit
   bigip_control.model.ltm.Pool
   bigip_control.model.ltm.PoolEdit
   bigip_control.model.ltm.PoolMembers
   bigip_control.model.ltm.PoolMembersEdit
   bigip_control.model.ltm.Node
   bigip_control.model.ltm.NodeEdit
   bigip_control.model.ltm.Rule
   bigip_control.model._kinds.Object
   bigip_control.model._kinds.Edit
   bigip_control.model.addresses.IPv4Destination
   bigip_control.model.addresses.IPv6Destination
