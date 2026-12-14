BIG-IP Python bindings
======================

Build the PyO3 wheel with ``maturin develop --manifest-path
wrapper/python/Cargo.toml``. In that environment run
``sphinx-build -b html wrapper/python/docs /tmp/bigip-python-manual``.

.. code-block:: python

   from f5orchestrator import Graph, invoke

   response = invoke("monitor_policy", "min 1 of { /Common/tcp /Common/https }")
   graph = Graph.from_archive("east.ucs", format="ucs", authority="east")
   print(graph.virtual_server("/Common/checkout").destination.address)

``invoke`` runs in-process and returns a result or error envelope. The typed
graph uses Python ipaddress values. FixtureRollout supports promotion and
rollback entirely in memory. See the package README for the fixture example.


API reference
-------------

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
   f5orchestrator.adaptor.Adaptor
   f5orchestrator.adaptor.ManagedObject
   f5orchestrator.adaptor.ManagedVirtualServer
   f5orchestrator.adaptor.ManagedPool
   f5orchestrator.adaptor.ManagedRule
   f5orchestrator.adaptor.ManagedMonitor
   f5orchestrator.adaptor.ManagedDnsPool
   f5orchestrator.adaptor.ManagedWideIp
   f5orchestrator.rest.RestClient
   f5orchestrator.rest.Route
   f5orchestrator.rest.Response
   f5orchestrator.adaptor.ProjectionUnavailableError
   f5orchestrator.adaptor.DriverError
   f5orchestrator.adaptor.ObjectId
   f5orchestrator.adaptor.ObjectKind
   f5orchestrator.adaptor.Observation
   f5orchestrator.adaptor.ObservationState
   f5orchestrator.drivers.IControlRest
   f5orchestrator.drivers.SSH
   f5orchestrator.drivers.TMSH
   f5orchestrator.drivers.SCF
   f5orchestrator.drivers.UCS
   f5orchestrator.drivers.QKView
   f5orchestrator.estate.Estate
   f5orchestrator.estate.EstatePreview
   f5orchestrator.estate.PlannedChange
   f5orchestrator.estate.DeploymentBlocker
   f5orchestrator.estate.DeploymentCheck
   f5orchestrator.estate.FixtureBackend
   f5orchestrator.estate.check_deployment
   f5orchestrator.estate.deploy
   f5orchestrator.adaptor.MonitorPolicy
   f5orchestrator.adaptor.parse_monitor_policy
   f5orchestrator.application.BlueGreen
   f5orchestrator.application.Canary
   f5orchestrator.application.Ingress
   f5orchestrator.application.Release
   f5orchestrator.estate.Authority
   f5orchestrator.estate.DesiredObject
   f5orchestrator.estate.Manifest
   f5orchestrator.estate.Site
   f5orchestrator.application.TrafficAllocation
   f5orchestrator.application.WeightedTarget
   f5orchestrator.application.StageStep
   f5orchestrator.application.ReleasePlan
   f5orchestrator.application.ReleaseStage
   f5orchestrator.application.plan
   f5orchestrator.estate.preview
   f5orchestrator.profile.BytecodeRecord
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
   f5orchestrator.profile.replay
   f5orchestrator.profile.disassemble
   f5orchestrator.estate.ConnectedPreview
   f5orchestrator.estate.FixtureWrite
   f5orchestrator.estate.ObservedObject
   f5orchestrator.estate.RehearsalResult
   f5orchestrator.estate.preview_with_drivers
   f5orchestrator.estate.rehearse
   f5orchestrator.estate.inspect_rest

Examples
--------

Follow the package README to read an archive or rehearse a promotion and
rollback. The individual class pages link each public property and method.
