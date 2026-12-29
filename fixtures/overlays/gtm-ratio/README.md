# LAB-27 existing DNS pool member ratio fixture

This pack permits one synthetic capability for `21.1.0.4` build `0.0.3`:
`gtm/pool/a#set-member-field@tmsh-transaction`. It does not qualify a device or
permit a public write. Do not include it in a release build.

From the control repository root, run the public refusal test first:

```sh
env -u BIGIP_PRIVATE_CATALOGUE cargo test --locked -p bigip-control --test gtm_member_ratio
```

Then use the absolute path of this private overlay to run the two positive and
negative synthetic cases:

```sh
BIGIP_PRIVATE_CATALOGUE="$PWD/fixtures/overlays/gtm-ratio" \
  cargo test --locked -p bigip-control --test gtm_member_ratio -- --ignored
```

The fixture begins with a server in `/Common`, two server virtuals, and an A pool
with two existing members. The blue member has ratio 2, the green member has
ratio 7, and the pool has TTL 60. The SDK changes blue to 3 and reverts it to 2.
Each direction has one rehearsal without submit and one submitted transaction.
Each has one GTM edit and the run fence. Readback covers the two members, their
order and ratios, the TTL, and the two server virtuals and their destinations.
The comparison of the stored GTM objects excludes only the pool generation.
A separate fixture changes blue to 4 after the SDK preview. The SDK must refuse
that preview with no rehearsal or submission and leave the outside change in
place.

The earlier LAB-125 managed-bridge test did not change the ratio of an existing
member. This fixture is independent of that evidence. LAB-27 live qualification
remains gated on DNS runtime readiness, a reviewed VM 214 rollback point and an
isolated scratch configuration. All 11 remaining DNS records stay unpromoted.
