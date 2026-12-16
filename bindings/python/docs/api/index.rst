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
   from bigip_control.adaptor import Adaptor
   from bigip_control.drivers import SCF

   appliance = Adaptor(driver=SCF(sys.argv[1]), authority="east")
   virtual = appliance.virtual_server(sys.argv[2])
   print(virtual.destination.address)
   if (pool := virtual.pool) is not None:
       print(pool.partition, pool.folder)
       for member in pool.members:
           if (endpoint := member.endpoint) is not None:
               print(member.name, endpoint.address, endpoint.route_domain, endpoint.port)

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

   bigip_control.drivers.IControlRest
   bigip_control.drivers.SSH
   bigip_control.drivers.TMSH
   bigip_control.drivers.SCF
   bigip_control.drivers.UCS
   bigip_control.drivers.QKView

Read a topology snapshot
~~~~~~~~~~~~~~~~~~~~~~~~

The example reads an SCF, UCS or QKView. The snapshot must contain a virtual
server, its pool and monitor, an iRule and a BIG-IP DNS wide IP. The program
reads the fields that the snapshot contains. It opens no connection.

.. code-block:: sh

   python bindings/python/examples/archive.py scf fixtures/archive-objects.scf

For another format, pass ``ucs`` or ``qkview`` and the path of your snapshot. The
optional third argument is the partition and folder. The default is
``/Tenant/App``.

.. literalinclude:: examples/archive.py
   :language: python

Preview a REST request target
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

:func:`bigip_control.rest.request_target` encodes a v21 route template, the path
parameters and a query mapping. Do not escape the parameters. The function opens
no connection. The example prints the encoded target of a pool member.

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
   bigip_control.adaptor.ObjectKind
   bigip_control.adaptor.Observation
   bigip_control.adaptor.ObservationState
   bigip_control.adaptor.MonitorPolicy
   bigip_control.adaptor.parse_monitor_policy

Parse a pool monitor policy
~~~~~~~~~~~~~~~~~~~~~~~~~~~

Install the Python package. Then run
``python bindings/python/examples/monitor_policy.py``. To parse your own policy,
pass a quoted tmsh monitor expression as the first argument.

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
   bigip_control.estate.ServingPath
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

Install the Python package. Then run
``python bindings/python/examples/estate.py rollback fixtures/estate/checkout-rehearsal.json``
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
``python bindings/python/examples/estate.py release fixtures/estate/checkout-two-site-release.json``.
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

   bigip_control.connections.ConnectionEndpoint
   bigip_control.connections.LegCounters
   bigip_control.connections.Connection
   bigip_control.connections.ConnectionTable
   bigip_control.connections.ConnectionSample

Plan a declared application
~~~~~~~~~~~~~~~~~~~~~~~~~~~

The Declarative API of BIG-IP 21.1 holds all the objects of one application in
one declaration. :func:`bigip_control.declared.plan` compares two declarations
and opens no connection. :meth:`~bigip_control.adaptor.Adaptor.check_declared`
shows what prevents the plan on a device.

Set ``BIGIP_HOST``, ``BIGIP_USERNAME`` and ``BIGIP_PASSWORD``. Then pass the path
of the application to this example. No driver has a qualified write yet. Thus
``--apply`` raises a :class:`~bigip_control.adaptor.DriverError` with the code
``deployment_blocked``, and sends nothing.

.. literalinclude:: examples/declared.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.declared.Resource
   bigip_control.declared.Declaration
   bigip_control.declared.plan
   bigip_control.declared.Plan
   bigip_control.declared.Action
   bigip_control.declared.Change
   bigip_control.declared.ResourceAction
   bigip_control.declared.Member
   bigip_control.declared.Applications
   bigip_control.declared.ApplicationRead
   bigip_control.declared.ObservedApplication
   bigip_control.declared.ObservedResource
   bigip_control.declared.Check
   bigip_control.declared.Blocker
   bigip_control.declared.BlockerReason
   bigip_control.declared.Comparison
   bigip_control.declared.Unconfirmed
   bigip_control.declared.Doubt
   bigip_control.declared.Applied
   bigip_control.declared.ApplyError
   bigip_control.declared.Outcome
   bigip_control.declared.DeclarationError
   bigip_control.declared.DeclarationReason
   bigip_control.declared.compare
   bigip_control.declared.ComparedApplication
   bigip_control.declared.rehearse
   bigip_control.declared.Fault

Use any tmsh component
~~~~~~~~~~~~~~~~~~~~~~

:meth:`Adaptor.tmsh <bigip_control.adaptor.Adaptor.tmsh>` reads any component, and a
:class:`~bigip_control.tmsh.Writer` changes the device. Set ``BIGIP_HOST``,
``BIGIP_USERNAME``, ``BIGIP_PASSWORD`` and ``BIGIP_KNOWN_HOSTS``. Then pass the path of a
pool and a description to this example. To use iControl REST, set
``BIGIP_TMSH_TRANSPORT=rest``.

.. literalinclude:: examples/tmsh_change.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.tmsh.Query
   bigip_control.tmsh.Action
   bigip_control.tmsh.Output
   bigip_control.tmsh.Entry
   bigip_control.tmsh.read
   bigip_control.tmsh.Writer
   bigip_control.tmsh.Command
   bigip_control.tmsh.Verb
   bigip_control.tmsh.Mode
   bigip_control.tmsh.Delivery
   bigip_control.tmsh.ChangeError

Supply the secrets of a plan
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

A plan has a :class:`~bigip_control.secrets.SecretToken` in place of each secret.
:func:`bigip_control.estate.secrets` lists the tokens for each authority. A
:class:`~bigip_control.secrets.SecretMap` says where each secret is and which
applications can use it. It contains no secret.

A :class:`~bigip_control.secrets.SecretAgent` has a function for each kind of
source. Pass the path of a map and the path of a manifest to this example.

.. literalinclude:: examples/agent_secrets.py
   :language: python

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.secrets.SecretToken
   bigip_control.secrets.SecretMap
   bigip_control.secrets.SecretLookup
   bigip_control.secrets.SecretAgent
   bigip_control.secrets.SecretSource
   bigip_control.secrets.SecretValue
   bigip_control.secrets.SecretError
   bigip_control.secrets.SecretReason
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
:meth:`~bigip_control.objects.Draft.plan` puts the changes in a safe order. These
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
