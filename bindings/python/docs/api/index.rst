BIG-IP Python bindings
======================

The Python package gives typed views of BIG-IP objects, estate transactions and
application rollout plans in stages.

.. toctree::
   :maxdepth: 1

   glossary

- :class:`bigip_control.Adaptor` gives the devices. A :class:`bigip_control.Device`
  loads objects and changes them through REST, tmsh and archive drivers.
- :class:`bigip_control.estate.Estate` previews a manifest, compares it with the
  target and deploys it to a fixture.
- :func:`bigip_control.application.plan` plans blue/green and canary stages on
  the traffic topology of an estate.

Run this example with the path of an SCF and the full path of a virtual server:

.. code-block:: python

   import sys

   from bigip_control import Adaptor, Connection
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

Values and offline operations
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.Endpoint
   bigip_control.pool
   bigip_control.invoke

Adaptor and drivers
~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.Adaptor
   bigip_control.Device
   bigip_control.Transaction
   bigip_control.Preview
   bigip_control.Estate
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
   bigip_control.Observation
   bigip_control.FieldState
   bigip_control.Key
   bigip_control.Providers
   bigip_control.Connection
   bigip_control.RestDriver
   bigip_control.TmshDriver
   bigip_control.ArchiveDriver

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
   bigip_control.errors.StaleError
   bigip_control.errors.InDoubtError
   bigip_control.errors.LastAttempt
   bigip_control.errors.RunRef
   bigip_control.errors.PartialError

Network observations
~~~~~~~~~~~~~~~~~~~~

Read network configuration into a view before comparing values or preparing
a separate change.

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.net.Vlan
   bigip_control.model.net.Self
   bigip_control.model.net.Trunk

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
   bigip_control.driver.rest.Response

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
   bigip_control.estate.ServingPath
   bigip_control.estate.preview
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
   bigip_control.extension.adopted
   bigip_control.extension.Query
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
   bigip_control.document.as3.Pool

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
   bigip_control.document.declarative_api.parse
   bigip_control.document.declarative_api.Application
   bigip_control.document.declarative_api.Resource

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
   bigip_control.model.ltm.PoolMember
   bigip_control.model.ltm.PoolMemberEdit
   bigip_control.model.ltm.Node
   bigip_control.model.ltm.NodeEdit
   bigip_control.model.ltm.Rule
   bigip_control.model._kinds.Object
   bigip_control.model._kinds.Edit
   bigip_control.model.addresses.IPv4Destination
   bigip_control.model.addresses.IPv6Destination

Inspect IP addresses and route domains
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. autosummary::
   :toctree: api
   :nosignatures:

   bigip_control.model.addresses.ScopedIPv4Address
   bigip_control.model.addresses.ScopedIPv6Address
   bigip_control.model.addresses.Port
   bigip_control.model.addresses.Network
   bigip_control.model.addresses.parse_address
   bigip_control.model.addresses.scoped_address
   bigip_control.model.addresses.destination
   bigip_control.model.addresses.Address
   bigip_control.model.addresses.Destination
   bigip_control.model.addresses.PlainAddress
