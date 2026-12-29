# Verify a fleet TLS rollout

The `tls_verify_rollout` operation evaluates supplied evidence with the SDK's
fleet verifier. It makes no device requests. Send protocol version 1 with the
following `input` fields.

| Field | Contents |
|---|---|
| `request` | `generation`, `scopeRevision`, `expectedLeaf`, `evidenceNotBefore`, `leafExpiresAt`, `maxEvidenceAge` and the ordered `required` paths |
| `inventory` | Observed `scopeRevision`, boolean `complete` and `selections` of `path`, `observedAt` and optional `selectorDigest` and `leaf` |
| `proofs` | Independent handshake receipts |
| `now` | Evaluation time |

A required path contains `path`, `selectorDigest`, `verificationName` and
`trustRevision`. A path has `member`, a qualified `listener`, and `selector`
(`sni`, `default-profile`, `irule` or `ltm-policy`). Supply a qualified
`selectorObject` for `irule` or `ltm-policy`. Use a null or absent `serverName`
for a default-profile path without SNI, and still supply its verification name.

Each handshake has `generation`, `scopeRevision`, `path`, `observedAt`,
`freshHandshake` and `chainVerified`. Include `servingMember`, `leaf`,
`selectorDigest`, `trustRevision` and `verifiedName` when established.
A leaf contains a normalized hexadecimal `serial` and `sha256` digest.
Scope, selector and trust revisions use hexadecimal SHA-256 digests.

Encode times and the maximum evidence age as unsigned decimal **strings**
within the 64-bit range. The result uses a decimal string for `evaluatedAt`
as well, preserving values beyond JSON's interoperable integer range.
The [typed browser helper](../../wasm/README.md#verify-a-fleet-tls-rollout)
converts those fields to and from `bigint`.

The result contains `generation`, `reviewedScopeRevision`,
`observedScopeRevision`, `evaluatedAt`, `complete`, `scopeHolds` and
`selections`. Each selection contains its approved `path` and `status`.
A valid held evaluation returns `complete: false`; an invalid request
uses the protocol error envelope.
