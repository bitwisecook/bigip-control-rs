# Estate SDK implementation evidence

[Work in dependency order](tasks.md) · [Conformance cases](conformance.md)

## T00 fixture integrity

The integration checkout includes design revision `a2814f982` and target
`c21dda5e2`. The latter supersedes the repository map's target
`532cc4a7b`. Qualification uses the pinned companion checkout tags
`bigip-shared-object-v13` and `bigip-connections-v1.3`.

The synthetic fixture SHA-256 is
`7ca9eaffb07fb3a5272afb39d10b5d6a9ffb74b3bd3e79a8108238f3c8583336`.
The loader checks the schema, all 12 shape rows, all 30 pair traces and all 14
join rows. The recorder compares exact ordered calls, including native writes
separately from logical submissions. T00 exercises I00 and I12 at the fixture
boundary.

| Check | Result |
|---|---|
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract refused_waf_still_counts_an_unexpected_pool_write` before trace verification | 1 failed. The unchecked recorder accepted a Shop pool write after HTTP and WAF submissions. |
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test estate_contract` | 8 passed. The same write fails trace verification at index 2. A duplicate allocation and a missing standby read also fail trace verification. |
| `cargo +1.101.0 test --locked --offline -p bigip-estate --test providers` | 2 passed. |
| `cargo +1.101.0 clippy --locked --offline -p bigip-estate --test estate_contract -- -D warnings` | Passed. |

The expected attempt sequence in P05 stays HTTP, then WAF. The recorder detects an
extra native call even without a Shop submission. These tests are harness
qualification. A real decision loop, durable state, crash recovery, CARS
settlement and lab behavior require their own evidence. T01 is eligible.
