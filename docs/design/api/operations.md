# Supplied secrets, operational policy and observability

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Public API](README.md) · [Appliance sessions](adapter.md#native-capabilities-and-ownership) · [Hosts](runtime.md) · [Configuration audits](audit.md)

A host installs providers on an instance of a client, planner, collector or worker. Give each instance only the capabilities that it must have. There is no global secret lookup, logger, tracer or registry, and no mandatory network service. A host can use its own configuration, identity system, secret store, logging library or OpenTelemetry SDK.

The portable model contains only data contracts. Implementations and the dependencies of exporters are outside the model.

## Scope providers to one host instance

Install credential and secret providers at the [adaptor](../../glossary.rst#term-Adaptor) boundary. Give execution and audit their own reporting providers. Keep token resolution in the driver operation that needs the protected value.

<a id="operations-flow-diagram"></a>

<!-- diagram: linked secret-flow -->

![A token passes to an admitted operation. The resolver supplies the value when the driver prepares the native request.](../../guides/secret-flow.svg)

[Resolve a secret in Python](../../../bindings/python/docs/index.md#use-secrets) · [Record redacted evidence](operations.md#artefacts-and-evidence) · [Diagram source](../../guides/secret-flow.dot)

## Defaults and replacements

| Concern | Small single-process host | Enterprise integration |
|---|---|---|
| Credentials | Opaque credential, open session or callback from the caller | Scoped resolver with expiry, renewal and revocation |
| Authorisation | Explicit local scope and configured permissions | Host identity, policy decisions, separation of duties and change windows |
| Logging | Optional callback for redacted structured events, or JSON lines to a supplied stream | Structured logger or OpenTelemetry log bridge |
| Tracing and metrics | No-op hooks, optional in-memory recorder for tests | OpenTelemetry bridge from the host, with context propagation and export |
| Decision history | Durable transition records for live work, local query by run | Independent retained audit stream, reliable relay and retention policy |
| Artefacts | Immutable buffers for offline work and protected journal storage for live work | Customer blob service with streaming, access checks and retention |
| Scheduling | Supplied clock and bounded local limits | Shared quotas, maintenance windows and admission policy for each site |

Exporters, vendor clients, agents and policy servers are optional integrations.

## Secrets and sessions

Keep these credentials and keys in separate scopes:

- the login for the device
- the secrets in the configuration
- the encryption keys of the journal
- the credentials of exporters.

A caller can supply an open reader or an opaque session factory. It can also bind an opaque secret to a local handle. A local handle never becomes a portable secret reference by accident.

```python
providers = Providers(
    credentials=caller_sessions,
    secrets=caller_secret_resolver,
    events=structured_log_callback,
    telemetry=host_telemetry,
)
with Adaptor.open(drivers, providers=providers) as adaptor:
    device = adaptor.device("east-a")
    view = device.load("ltm/pool", name="/Payments/checkout")
```

An application can name a logical reference to a certificate or a key. The host maps that reference to a permitted provider in the target scope. A job that is pushed contains no literal credential. A remote worker must have an independently authorised mapping for every reference that it uses.

| Port | Input → result |
|---|---|
| `SecretResolver.resolve` | Location, version and source of one secret → value, or nothing. This is [in the code](../secrets.md#the-resolver), and the driver calls it for each write. |
| `SecretProvider.describe` | Scoped reference, purpose, target and version requirement → opaque version proof, permitted use, expiry or unavailable |
| `SecretProvider.acquire` | Same request, expected proof and minimum lifetime → lease with bounded access, version and expiry. The lease cannot be serialised. |
| `SecretLease.use_with` | Approved operation callback → operation result. The material does not go into ordinary return records. |
| `SecretProvider.renew / release` | Lease handle and expected version → renewed lease, superseded, revoked, expired or released |
| `CredentialProvider.resolve` | Verified binding, caller, purpose, trust profile and deadline → scoped session or credential grant for the session factory |
| `SessionFactory.open / close` | Approved connection and grant → identified session and capabilities. A close releases only resources that the session owns. |
| `KeyProvider.open` | Store namespace, key ID and purpose → local encryption handle or refusal |

### Values that the caller supplies

- A supplied value stays in an opaque handle that is local to the instance. The handle has a redacted text form and a bounded lifetime. Reject any effort to serialise it.
- If a durable job must have the value after a restart, there must be a provider mapping that can recover it. If there is none, return a blocker for a missing input.
- Never save a short-lived handle as proof of availability.

### Device sessions

- Rotate the session for device authentication independently of the application intent.
- If a pooled session is revoked or expired, or its identity does not match, do not use it again. Get a new verified session before new work.
- If an operation was possibly delivered, inspect it by its original attempt identity. A refreshed session is not a reason to do the operation again.

### Secrets in the configuration

The page [Secrets on BIG-IP](../secrets.md) tells how a value gets to the device, and how the device protects it. A `SecretProvider` is a resolver that also has leases, for an agent that must prove the version of a secret. A store that has no leases needs only `resolve`.

- Pin the approved version, or a fingerprint that the provider issued, in the plan. A rotation is a material change of the desired state.
- Resolve that exact version when you use it. Never silently use the latest version instead.
- A write-only field must have a verification proof. For a reversible step, it must also have a previous version that can be recovered.
- Examine the availability again through the full rollback window. If the required proof or the restoration is not available, block the operation.

### Protection of the material

- The resolver can run the protected operation through a local service. Then the caller does not get the bytes of the secret.
- Native code that must have access to the bytes keeps their lifetime short. It clears the buffers that it owns where that is supported.
- Protect before-images, archives and raw replies as sensitive content.
- After a failure, return a safe reason code and an opaque incident reference. Do not copy provider errors, credential locators, raw device responses or values that come from a secret into diagnostics.
- The version proofs that planning uses stay protected.

## Operational controls

| Contract | Decision |
|---|---|
| `AuthorisationPolicy.evaluate(actor, action, scope, resource, planDigest, time)` | Permission with constraints and expiry, denial or indeterminate. Evaluate again at admission, grant and effect. |
| `ApprovalPolicy.check(decisions, requiredRoles, scope, digest, time)` | Satisfied, pending or invalid. Bind an exception to its subject, change, reason, approver and expiry. |
| `MaintenancePolicy.window(scope, impact, time, duration)` | Open until a time, next window, blocked or exception required. Supply a separate policy for urgent recovery. |
| `RateLimiter.acquire(scopeKeys, class, cost, deadline)` | Bounded grant, retry time or refusal. Apply the limits for tenant, site, group, device and operation together. |
| `Clock.now / monotonic` | Authoritative wall time for events, and elapsed budget for callers. Supply a fake clock in tests. The time of the store stays authoritative for grants. |

The host authenticates the principal independently of the payload. Each of these actions has a separate permission: read, compare, plan, adopt, approve, apply, restore, retire, and access to the history.

An unknown or revoked permission prevents new effects. Record any recovery obligation that is not complete, and notify an authorised operator. When a change window closes, new forward actions stop. Permitted inspection continues. Never assume that a rollback or a weaker security mode is authorised. Give the scheduler the decisions and the next eligible time.

## Telemetry without coupling

Use three independent outputs:

- **Structured logs** explain operations.
- **Metrics and traces** describe performance and causes.
- **Decision records** supply a history that shows who made each decision.

A configuration audit makes observations and findings. They are a fourth set of data, and you query them separately.

| Port | Contract |
|---|---|
| `EventSink.emit(event)` | Submission of a bounded event that does not block. Return accepted, filtered or dropped. |
| `TraceBridge.extract / inject` | Validate an optional carrier at a trust boundary and emit the permitted trace context. If the parent is not applicable, start a new root or a link. |
| `TraceBridge.start / finish` | Operation, parent context or links, safe attributes and timestamps → scoped span handle, then final outcome. |
| `Meter.add / record / observe` | Instrument name, numeric value, unit and bounded attributes → counter, histogram or gauge update. |
| `AuditSink.append(batch, cursor)` | Ordered decision records for each declared stream → durable receipt through a sequence number, retry, conflict or refusal. |
| `Telemetry.flush / shutdown` | Deadline → flushed, pending or timed out. The host owns the shutdown of a shared SDK. |

The OpenTelemetry integration maps these interfaces to the tracer, meter and logger providers of the host. The host selects the samples, resources, processors and OTLP export. Do not install global SDK state, and do not export the same event two times.

A typed pure operation returns diagnostics. Its caller instruments the operation, because telemetry must not change a plan digest or the output of a reducer.

These rules apply to the trace context:

- Propagate an optional W3C trace context through the carrier metadata that the host approved. Put trace and span IDs in logs where they are available.
- An incoming context is only a correlation hint that you cannot trust. A trace ID is never an idempotency key or a credential.
- Remove baggage by default. Use an allowlist for each attribute that you propagate.
- Keep correlation metadata outside signed semantic payloads and plan hashes.

A run can wait days for approval. Do not keep one span open for that time. Use a span for a bounded operation, such as one of these:

- `intent.render`, `estate.place` or `plan.admit`
- `work.claim`, `device.observe` or `device.submit`
- `attempt.inspect`, `audit.compare` or `repair.propose`.

Link asynchronous work to its producer, and link a retry to the original attempt. Link a fan-in to a bounded number of contexts that contribute to it. The stable run and work IDs make correlation possible after a restart or when samples are missing.

### Structured event example

```json
{
  "schema": "bigip.event.v1",
  "time": "2026-12-15T10:27:12Z",
  "severity": "WARN",
  "event": "device.submit.uncertain",
  "component": "worker",
  "operation": "submit",
  "outcome": "uncertain",
  "reason_code": "response_lost",
  "run_id": "run-72",
  "work_id": "work-148",
  "attempt_id": "attempt-7",
  "duration_ms": 1800,
  "trace_id": "f08c56a915b346ef99ac98c91108ba91",
  "span_id": "b9c68eebc63a14d2"
}
```

These fields are required: a stable event name, schema, timestamp, severity, component and outcome. The other fields are optional and scoped. Before you call any sink, validate the event against an allowlist. This also applies to error paths.

Use opaque IDs that obey the policy of the tenant. Do not use dynamic field names without a limit. Never emit these items:

- native configuration
- request bodies, headers or commands
- literal values from a difference
- arbitrary exception strings.

### Instruments

| Instrument | Kind and unit | Permitted example attributes |
|---|---|---|
| `bigip.operation.duration` | Histogram, seconds | component, operation, outcome |
| `bigip.work.pending` / `bigip.work.oldest_age` | Gauges, count and seconds | bounded route class, priority |
| `bigip.attempts` | Counter, attempts | operation, delivery class, outcome |
| `bigip.barrier.remaining` | Gauge, members | role class, barrier kind |
| `bigip.audit.age` / `bigip.audit.coverage` | Gauges, seconds and fraction of required subjects | scope class, facet |
| `bigip.drift.findings` / `bigip.repairs` | Counters, occurrences | class, disposition |
| `bigip.telemetry.dropped` | Counter, records | sink class, reason |

Set a limit for the vocabulary of each attribute. This includes roles and routes that a customer configures. Never label a metric with an object path or an arbitrary tenant name. Never label it with the ID of a run, work item or device.

Keep the detailed diagnosis in authorised logs and history. Publish the freshness and the incomplete coverage separately. If there are no samples, the value is unknown.

### Failure and retention

A slow logger, disabled tracing or a disconnected collector cannot block a device result. Set limits on buffers, discard optional events and count the losses. Show the health of an exporter without recursive logs. The release of a span or a failed flush cannot cause a retry of the business operation.

If an audit trail is required, append these items in the same consistency boundary as the transition:

- the decision ID, the actor and the action
- the target scope, the transition and its version
- the plan digest and the policy IDs
- the reason and the evidence references
- the outcome and the time.

Send the records to external sinks through a recoverable outbox. Remove duplicates by stream and sequence. A mandatory remote acknowledgement can be a gate for the next effect. If a mandatory record fails, stop new grants and keep outstanding attempts for inspection. Never discard an outcome because a remote history sink is not available. During backpressure, keep the capacity for receipts and inspection available.

## Artefacts and evidence

The artefact store has these operations:

- `ArtifactStore.begin(type, scope, limits)` returns a scoped upload.
- `write(chunk)` applies bounded backpressure.
- `seal(expectedDigest, length)` makes sure that the content is correct and returns an immutable [reference](README.md#common-records).
- `open(ref, range)` streams authorised bytes. Before you use a partial read, it must have its own integrity proof, or the full content must be verified.
- `pin(ref, reason)`, `unpin` and a conditional `collect` control the retention.

A failed upload has no published reference. Collect staged data that has no reference after a grace period.

Commit a reference only after the storage is verified. Do not collect any of these items while they are reachable:

- before-images and plans
- pending results
- the audit expectations that are in use
- material that unresolved attempts and rollback must have.

Authorise access to the content separately from access to the status. Configure quotas, retention, tenant isolation and key rotation in the host. A missing object, a failed integrity test or an unavailable key blocks the dependent effects. It also causes a recoverable diagnostic.
