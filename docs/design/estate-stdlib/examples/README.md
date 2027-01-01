# Proposed input documents

[Design index](../README.md) · [Walkthrough and expected renders](../shop.md) · [Device views](device-views.md) · [Provider recipes](provider-recipes.md)

Read these as data examples for design review. The proposed `estate.design/v1` documents are separate from today's concrete native document version 1. They are neither deployable input nor a new requirement to store YAML. A `---` boundary separates independent documents.

Start with [the proposed authoring boundary](authoring.md). It separates the three kinds of assignment, uses requirements without operation lists and demonstrates two applications under the same policy. The original matrix remains useful as a worked expansion. Its inline roster and provider choices use the shorthand explained below.

| File | Meaning |
|---|---|
| [portable-roots.yaml](portable-roots.yaml) | An application-neutral HA estate, a shared policy and two separate application owners |
| [portable-assignments.yaml](portable-assignments.yaml) | Onboarding, security release, Store and Help assignments, followed by separate inventory and claims |
| [workloads.yaml](workloads.yaml) | Three complete revisions of one Shop application. Select one. No inheritance or hidden incremental patch |
| [shared.yaml](shared.yaml) | WAF, HTTP profile, iRule, TLS settings, trust bundle and monitor template |
| [onboarding.yaml](onboarding.yaml) | One portable baseline for all three estates |
| [policy.yaml](policy.yaml) | A shared typed value imported by the estates. Contains common purpose mappings, provider profiles and operating policy |
| [estates.yaml](estates.yaml) | Pair, site with GTM and two-site global. Each supplies its devices, authority domains, placement and publication decisions |
| [four-tier.yaml](four-tier.yaml) | Additional two-site estate design and assignment using the same Shop definition. T3 alone supplies backend SNAT |
| [four-tier-snapshot.yaml](four-tier-snapshot.yaml) | Independently versioned observation set and example claims for the [routed estate](four-tier.md). Includes a spare T2 per site and four static T3 pairs |
| [observations.yaml](observations.yaml) | Compact synthetic inventory and provider results. Only the sites selected by the estate enter a run |
| [assignment.yaml](assignment.yaml) | The AWS Shop revision assigned to the single GTM site. Change the two pins and scope to explore the matrix in a separate fixture deployment |

## How to read the shorthand

- Identity and namespace are scoped to one example installation. Each estate alternative is a separate hypothetical deployment. Do not assign several of them the same live subject and DNS authority. The three workload revisions can also be reviewed as a sequence within one estate.
- `policy` supplies default sections. `bindings` completes the purpose map with exactly one provider per remaining purpose. `inventory.source` names the configured provider instance. `device-inventory` names its purpose for onboarding. `siteDefaults` supplies selected inventory records including the fixed self addresses. The conditional managed interface allocator is unused here. An estate managing new interface leases must bind that requirement to an actual capacity provider.
- The roster is the selected result for snapshot 17. Inventory and the named site section supply the corresponding facts. Each `hostOctet` selects the fixed host part of each attached /24. Port 1.1 carries the tagged VLANs. Management uses its own path. Each site has a different default space. Both IPAM scope mappings are explicit subnets of that site's routed domain. All subnet and address examples are illustrative.
- Each platform assignment expands over the authority's members with the selected attachment and capability parameters. A shared installed export has a separate owner assignment on every selected web authority. A shared value or template needs no device installation. The workload assignment only consumes the resulting proofs.
- `ec2` rows abbreviate the provider answer. Apply the profile's common state and application tag and each row's component tag. The service directory supplies addresses and the workload supplies the destination ports. `heldExample` and `issuedExample` are hypothetical preparation results. Never read them as permissions or prior ownership.
- `public-service` and `private-service` are publication purposes resolved by the service recipe. The validation zone uses its own authority. Public answer ownership or delegation and actual reachability must be proved outside these documents.
- The log sender is a platform exporter in the permitted `shop-edge` subnet. The estate is responsible for a verified BIG-IP log delivery path to it. Its TLS connection to the collectors traverses the private logging VIP even if the public and private VIPs share one pair. This avoids assuming that an appliance can send to its own VIP. Exclude the logging listener from the access-log source to avoid recursion.
- The examples specify desired application behaviour for cache failure and telemetry. Evidence for that behaviour comes from the application owner. They do not configure application processes or database replication.
- The policy uses logical profile names for access, module levels, cipher policy, saves and artefacts. A host must provide concrete grants, supported build facts, approved content digests, device identities, revisions and observations before admission. No secrets, real account access, active policies, signed approvals or provider receipts are included.
