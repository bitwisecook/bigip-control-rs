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
