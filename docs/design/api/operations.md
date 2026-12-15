# Supplied secrets, operational policy and observability

[Public API](README.md) · [Appliance sessions](adapter.md#native-capabilities-and-ownership) · [Hosting](runtime.md) · [Configuration audits](audit.md)

A host installs providers on a client, planner, collector or worker instance. Pass only the capabilities each instance needs. No global secret lookup, logger, tracer, registry or mandatory network service. Hosts may use their own configuration, identity system, secret store, logging library or OpenTelemetry SDK. The portable model contains data contracts. Implementations and exporter dependencies live at the edge.

## Defaults and replacements

| Concern | Small single-process host | Enterprise integration |
|---|---|---|
| Credentials | Caller-supplied opaque credential, open session or callback | Scoped resolver with expiry, renewal and revocation |
| Authorisation | Explicit local scope and configured permissions | Host identity, policy decisions, separation of duties and change windows |
| Logging | Optional redacted structured event callback or JSON lines to a supplied stream | Structured logger or OpenTelemetry log bridge |
| Tracing and metrics | No-op hooks, optional in-memory recorder for tests | Host-provided OpenTelemetry bridge with context propagation and export |
| Decision history | Durable transition records for live work, local query by run | Independent retained audit stream, reliable relay and retention policy |
| Artefacts | Immutable buffers for offline work and protected journal storage for live work | Customer blob service with streaming, access checks and retention |
| Scheduling | Supplied clock and bounded local limits | Shared quotas, maintenance windows and per-site admission policy |

All examples below are proposed interfaces. The initial local implementation can cover only the simple column. Exporters, vendor clients, agents and policy servers remain optional integrations.

## Secrets and sessions

Keep the device login, configuration secrets, journal encryption keys and exporter credentials in separate scopes. A caller can inject an already-open reader, supply an opaque session factory, or bind an opaque secret to a local handle. A local handle never becomes a portable secret reference by accident.

```python
providers = Providers(
    credentials=caller_sessions,
    secrets=caller_secret_resolver,
    events=structured_log_callback,
    telemetry=host_telemetry,
)
with Appliance.open(profile, authority="east-a", providers=providers) as device:
    view = device.load("ltm/pool", name="/Payments/checkout")
```

An application may name a logical certificate or key reference. The host maps that reference to an allowed provider in the target scope. A pushed job contains no literal credential. A remote worker must have an independently authorised mapping for every reference it uses.

| Port | Input → result |
|---|---|
| `SecretResolver.describe` | Scoped reference, purpose, target and version requirement → opaque version proof, allowed use, expiry or unavailable |
| `SecretResolver.acquire` | Same request, expected proof and minimum lifetime → non-serialisable lease with bounded access, version and expiry |
| `SecretLease.use_with` | Approved operation callback → operation result without exposing material in ordinary return records |
| `SecretResolver.renew / release` | Lease handle and expected version → renewed lease, superseded, revoked, expired or released |
| `CredentialProvider.resolve` | Verified binding, caller, purpose, trust profile and deadline → scoped session or credential grant for the session factory |
| `SessionFactory.open / close` | Approved profile and grant → identified session and capabilities. Closing releases only owned resources. |
| `KeyProvider.open` | Store namespace, key ID and purpose → local encryption handle or refusal |

- A caller-supplied value stays in an instance-local opaque handle with redacted formatting and a bounded lifetime. Reject attempts to serialise it. If a durable job needs it after restart, require a recoverable provider mapping or return a missing-input blocker. Never persist an ephemeral handle as proof of availability.
- For device authentication, rotate the session independently of application intent. Stop reusing pooled sessions on revocation, identity mismatch or expiry. Acquire a new verified session before new work. Inspect a possibly delivered operation by its original attempt identity. Refresh cannot justify repeating it.
- For a configuration secret, pin the approved version or provider-issued fingerprint in the plan. Rotation is a material desired-state change. Resolve that exact version at use. Never silently substitute the latest version. A write-only field needs a verification proof and a recoverable previous version for a reversible step. Recheck availability through the rollback window. Block if required proof or restoration is unavailable.
- The resolver may execute the protected operation through a local service without releasing secret bytes to the caller. Native code that must access bytes keeps their lifetime short and clears owned buffers where supported. Protect before-images, archives and raw replies as sensitive content.
- Return a safe reason code and opaque incident reference on failure. Do not copy provider errors, credential locators, raw device responses or secret-derived values into diagnostics. Version proofs used in planning remain protected.

## Operational controls

| Contract | Decision |
|---|---|
| `AuthorisationPolicy.evaluate(actor, action, scope, resource, planDigest, time)` | Allow with constraints and expiry, deny or indeterminate. Recheck at admission, grant and effect. |
| `ApprovalPolicy.check(decisions, requiredRoles, scope, digest, time)` | Satisfied, pending or invalid. Bind exceptions to subject, change, reason, approver and expiry. |
| `MaintenancePolicy.window(scope, impact, time, duration)` | Open until, next window, blocked or exception required. Supply a separate policy for urgent recovery. |
| `RateLimiter.acquire(scopeKeys, class, cost, deadline)` | Bounded grant, retry time or refusal. Apply tenant, site, group, device and operation limits together. |
| `Clock.now / monotonic` | Authoritative wall time for events and elapsed budget for callers. Supply a fake clock in tests. Store time remains authoritative for grants. |

The host authenticates the principal independently of the payload. Separate read, compare, plan, adopt, approve, apply, restore, retire and history access. Unknown or revoked permissions prevent new effects. Record any uncompleted recovery obligation and notify an authorised operator. A closing change window stops new forward actions. Continue permitted inspection. Never assume a rollback or weaker security mode is authorised. Expose decisions and next eligible time to the scheduler.

## Telemetry without coupling

Use three independent outputs. **Structured logs** explain operations. **Metrics and traces** describe performance and causality. **Decision records** provide attributable history. A configuration audit produces observations and findings, which are a fourth, separately queryable data set.

| Port | Contract |
|---|---|
| `EventSink.emit(event)` | Non-blocking, bounded event submission. Return accepted, filtered or dropped. |
| `TraceBridge.extract / inject` | Validate an optional carrier at a trust boundary and emit allowed trace context. Start a new root or link when parentage is inappropriate. |
| `TraceBridge.start / finish` | Operation, parent context or links, safe attributes and timestamps → scoped span handle, then final outcome. |
| `Meter.add / record / observe` | Instrument name, numeric value, unit and bounded attributes → counter, histogram or gauge update. |
| `AuditSink.append(batch, cursor)` | Ordered decision records per declared stream → durable receipt through sequence, retry, conflict or refusal. |
| `Telemetry.flush / shutdown` | Deadline → flushed, pending or timed out. The host owns shared SDK shutdown. |

The OpenTelemetry integration maps these interfaces to the host's tracer, meter and logger providers. The host chooses sampling, resources, processors and OTLP export. Avoid installing global SDK state or exporting the same event twice. Typed pure operations return diagnostics. Their caller instruments the operation so telemetry cannot change a plan digest or reducer output.

Propagate optional W3C trace context through the host's approved carrier metadata. Carry trace and span IDs in logs where available. Treat incoming context as untrusted correlation only. Trace IDs are never idempotency keys or credentials. Strip baggage by default. Allowlist any propagated attributes. Keep correlation metadata outside signed semantic payloads and plan hashes.

A run that waits days for approval should not keep one span open. Use spans for bounded operations such as `intent.render`, `estate.place`, `plan.admit`, `work.claim`, `device.observe`, `device.submit`, `attempt.inspect`, `audit.compare` and `repair.propose`. Link asynchronous work to its producer, retries to the original attempt and fan-in to bounded contributing contexts. The stable run and work IDs allow correlation after sampling or restarts.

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

A stable event name, schema, timestamp, severity, component and outcome are required. The rest are optional scoped fields. Validate events against an allowlist before invoking any sink, including error paths. Use opaque IDs subject to tenant policy. Never emit native configuration, request bodies, headers, commands, literal values from a diff or arbitrary exception strings. Avoid unbounded dynamic field names.

| Instrument | Kind and unit | Allowed example attributes |
|---|---|---|
| `bigip.operation.duration` | Histogram, seconds | component, operation, outcome |
| `bigip.work.pending` / `bigip.work.oldest_age` | Gauges, count and seconds | bounded route class, priority |
| `bigip.attempts` | Counter, attempts | operation, delivery class, outcome |
| `bigip.barrier.remaining` | Gauge, members | role class, barrier kind |
| `bigip.audit.age` / `bigip.audit.coverage` | Gauges, seconds and fraction of required subjects | scope class, facet |
| `bigip.drift.findings` / `bigip.repairs` | Counters, occurrences | class, disposition |
| `bigip.telemetry.dropped` | Counter, records | sink class, reason |

Names are proposed project instruments. Bound all attribute vocabularies, including configurable roles and routes. Never label metrics with object paths, arbitrary tenant names, run, work or device IDs. Keep detailed diagnosis in authorised logs and history. Publish freshness and incomplete coverage separately. No samples is unknown.

### Failure and retention

A slow logger, disabled tracing or disconnected collector cannot block a device result. Bound buffers, shed optional events, count losses and expose exporter health without recursive logging. Releasing a span or failing to flush cannot trigger a retry of the business operation.

For a required audit trail, append a decision ID, actor, action, target scope, transition and version, plan digest, policy IDs, reason, evidence references, outcome and time in the same consistency boundary as the transition. Emit to external sinks through a recoverable outbox. Deduplicate by stream and sequence. A mandated remote acknowledgement can gate the next effect. If mandatory recording fails, stop new grants and preserve outstanding attempts for inspection. Never discard an outcome because a remote history sink is down. Keep receipt and inspection capacity available during backpressure.

## Artefacts and evidence

`ArtifactStore.begin(type, scope, limits)` returns a scoped upload. `write(chunk)` provides bounded backpressure. `seal(expectedDigest, length)` verifies content and returns an immutable [reference](README.md#common-records). `open(ref, range)` streams authorised bytes. A partial read needs its own integrity proof or full verification before use. `pin(ref, reason)`, `unpin` and conditional `collect` manage retention. A failed upload has no published reference. Collect unreferenced staging data after a grace period.

Commit references only after verified storage. Do not collect reachable before-images, plans, pending results, current audit expectations or material required for unresolved attempts and rollback. Authorise access to content separately from status. Configure quotas, retention, tenant isolation and key rotation in the host. A missing object, failed integrity check or unavailable key blocks dependent effects and raises a recoverable diagnostic.
