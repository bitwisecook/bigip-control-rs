# WB-134: AS3 inverse readback

This catalogue permits synthetic writes on BIG-IP 21.1.0.4 build 0.0.3 with
AS3 3.56.0-10. It is private fixture evidence, not a qualified capability.

## Historical observation

The sanitised lab relay reported that trace 60 could undo a first deployment
immediately. In trace 61 a separate deployment had a recorded readback digest.
Deployment of another tenant changed the root ADC `id` and
`controls.archiveTimestamp` in the first tenant's GET response. Removal of the
other tenant also changed the root `schemaVersion`. Undo of the unchanged
first tenant refused with `bigip.preview.changed` and did not send a write.
The original trace 59 journal is unavailable. These observations explain the
reproduced trace 61 case, rather than proving the cause of trace 59.

## Proof and receipt compatibility

The ordinary AS3 read already omits the root request ID. The stored document,
lock key, partition checks, native comparison, and strict pre-send baseline
remain in use. The inverse now records a separate `as3-tenant-v1:` digest of
its attributable readback. For this digest only, omit root ADC `id`,
`schemaVersion` and `controls.archiveTimestamp`. Keep the rest of the
observation, including every field of the named tenant, its lock key and its
partition state. Names that occur within the tenant, or elsewhere in the ADC
controls, are not exceptions.

A receipt needs a complete declaration with an AS3 lock key and a present
partition, or a proved absence. A missing, unread or redacted declaration
cannot prove the whole tenant. An earlier unversioned SHA-256 receipt can
still prove the exact same complete observation. If its envelope has changed,
the digest alone cannot prove which fields changed. Refuse the inverse in that
case. Do not reinterpret the old digest as a projected one or rewrite old
receipts. An unknown receipt format also cannot prove the inverse.

The fixture gives Shop and Other separate tenant and partition states. An
independent synthetic writer changes Other and the global envelope, leaving
Shop and its lock key unchanged. With the earlier comparison Shop and the envelope are hashed together, so
the first inverse refuses. With the scoped proof:

- Deployment of Other, and deployment followed by removal of Other, each
  change the original baseline digest but leave Shop's inverse proof the same.
  The inverse sends one selective named removal of Shop, confirms its absence,
  and an independent read of Other confirms its state did not change.
- Changes to Shop, including names identical to the ignored envelope fields,
  still refuse with zero additional sends, even if its lock key is unchanged.
- The native dry run still refuses irreversible drift. Missing or unknown
  receipts, unread or redacted data, and an unattributable legacy comparison
  do not permit the inverse.

Run the public refusal and readback checks first, then the private fixture:

```sh
cargo test --locked -p bigip-control --features document-types --test as3_workload
BIGIP_PRIVATE_CATALOGUE="$PWD/fixtures/overlays/as3" \
  cargo test --locked -p bigip-control --features document-types \
  --test as3_workload -- --ignored
```

Keep the public write capability gated. Qualification needs a separate exact
build replay with the named tenant, unrelated tenant, independent readback,
actual drift refusal, and cleanup. The fixtures do not qualify a live device,
installed package or hosted release.

The [proposed live replay and held-journal procedure](live-replay.md) is a
separate offline acceptance plan for steward review. It grants no lab access.
