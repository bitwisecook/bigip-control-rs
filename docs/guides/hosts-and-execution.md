# Hosts and execution

[Stack manual](README.md) · [Language manuals](../../bindings/README.md) · [Execution contract](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-orchestration-execution.md)

The native Rust stack includes all the layers: the transport, the REST
protocol, the managed readers, the configuration model, lifecycle, estate,
application and the profiler. The public functions are different for each
host. If portable clients must have the same request and response shapes, use
the offline protocol.

## Choose the state store and delivery boundary

The host supplies intent and controls scheduling. The orchestrator records the next authorised operation. A worker claims and executes that operation. Keep the durable state with the component that owns recovery.

<a id="guide-hosts-and-execution-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The host submits to the journal. A worker takes the authorised unit, verifies its effect and records the result.](execution-flow.svg)

[Runtime contract](../design/api/runtime.md) · [Python run recovery](../design/async-calls.md#recovering-an-admitted-run) · [Diagram source](execution-flow.dot)

<a id="guide-hosts-and-execution-flow-example"></a>

Run the Python fixture with the binding installed. It reopens the same journalled run through the blocking and asynchronous facades. Both print committed.

```bash
python bindings/python/examples/adaptor/durable_run.py
```

## Host capabilities

| Host | Available functions |
| --- | --- |
| Rust | Native APIs for every layer. The orchestration of changes uses fixtures. |
| `bigip-control-bridge` | Native read commands, offline estate and application plans, saved trace replay, bytecode disassembly, and the `binding` JSON entry point. |
| Go, C, C++ and Java | Clients for the versioned offline operations through the local `bigip-control-bridge` process. Each manual describes the ownership of results and the host diagnostics. |
| Python, Ruby, Tcl, JavaScript and TypeScript | Loaded views, checked transactions and the versioned offline operations in the process of your program. |
| Browser WebAssembly | Versioned offline operations in memory through the generated module. The host supplies files or captured data. |
| VS Code | Read-only profiler views and CLI integration for configured BIG-IP access. Source links and the marks on edited ranges refer to the captured revision. |
| CLI query and report | Analysis of supplied configuration or report data with the shared model. Live collection and offline archive reads have different roles. |

The [wire protocol](../../bindings/protocol/docs/README.md) defines monitor
policy, estate preview, application plan, profile replay and disassembly.
Native device, graph and worker APIs use typed handles where they are
available. Before you copy an example for a different binding, read the object
references of your host.

## Run in process or supply a worker adaptor

The supplied Rust router calls workers in the same process, by authority. Each
part has its own responsibility:

- The application selects the stage and the gate decisions.
- The coordinator owns the plan and the checked transitions.
- The worker owns the writer and the scoped exchange with the device.
- The host owns the credentials, the persistence configuration, the telemetry
  inputs and any external queue.

The integration contract tells a caller how to carry worker requests and store
checkpoints. It also tells the caller how to keep the attempt identity through
a retry and a restart. Distributed queues and stores are extensions that the
caller supplies. An acknowledgement from a queue is not a readback from a
device or a verified stage.

An operator or host can read the error at the layer where the failure started.
The error keeps its meaning as it goes to the higher layers.

| Failure | Diagnostics to keep |
| --- | --- |
| Transport or protocol | Origin, delivery, operation class and sanitised native diagnostic. |
| Managed object read | Writer, authority, device identity, qualified path, requested projection and coverage. |
| Checked write or compensation | Exact initial state, forward and inverse, attempt and transaction identity, outcome and readback. |
| Estate or application | Plan and stage revision, weights before and after, original failure, pending objects with their reasons, and protected dependencies. |

[Native Rust and Python usage examples](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-rust-python-examples.md) · [Binding design](https://github.com/bitwisecook/tcl-lsp/blob/6c069906033462ca32328de14b928104813ac460/docs/design/f5/bigip-binding-operations.md)
