# Get started with BIG-IP in Ruby

[Ruby manual](index.md) · [Ruby API](../../../ruby-api/index.html) ·
[Architecture](../../../docs/design/layers.md#the-adaptor)

Install the `bigip-control` gem for your platform and Ruby version. If you have
a local bundle, use the actual path to its gem file.

```sh
gem install --local /path/to/bigip-control.gem
```

Run the commands from the source tree or the unpacked Ruby manual. The
examples use saved files and memory fixtures. They need no BIG-IP address
or credentials.

## Read a saved listener and TLS association

Run the [archive script](../examples/adaptor/archive_evidence.rb) on the
[saved SCF](../../../fixtures/archive-objects.scf). It loads the listener
and follows its default pool.

```sh
ruby bindings/ruby/examples/adaptor/archive_evidence.rb
```

```text
snapshot present /Tenant/App/backend
```

`present` describes the [observation](../../../docs/glossary.rst#term-Observation)
from the saved file. The view then supplies the pool name without another read.

<a id="ruby-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An archive read returns a view. A connected transaction uses starting evidence to compute a separate draft and preview.](../../../docs/guides/observation-flow.svg)

Run the [certificate path script](../examples/adaptor/certificate_path.rb)
on the [saved UCS](../../../fixtures/tls-path/backup.ucs). It follows the
client SSL profile to its certificate and key and checks the pair.

```sh
ruby bindings/ruby/examples/adaptor/certificate_path.rb fixtures/tls-path/backup.ucs /Shop/checkout
```

```text
certificate /Shop/shop.crt 4A0FC301
the pair matches
```

[ArchiveDriver](../../../ruby-api/BigIP/ArchiveDriver.html) ·
[Device#load](../../../ruby-api/BigIP/Device.html#method-i-load) ·
[Observation](../../../ruby-api/BigIP/Observation.html)

## Preview, commit and restore one pool member

The [complete pool script](../examples/adaptor/checked_pool_edit.rb) opens a
fixture authority. It checks that preview leaves the existing member ratio
at 2, reads 5 after commit and verifies 2 after the inverse.

<a id="ruby-pool-preview"></a>

<!-- example-links: ruby-getting-started-preview -->

```ruby
transaction.load
proposal = transaction.preview
abort "preview is blocked" unless proposal.ready?
changes = proposal.changes
puts changes.length
```

The excerpt uses the transaction from the full program. `load` reads its
baseline. `preview` computes the one proposed change without committing it.

```sh
ruby bindings/ruby/examples/adaptor/checked_pool_edit.rb
```

```text
true committed 5 2
```

[Transaction](../../../ruby-api/BigIP/Transaction.html) ·
[Checked execution and recovery](checked-execution.md)
· [Continue the original run after a timeout](checked-execution.md#find-the-admitted-run-after-a-wait-ends) ·
[Execution timeline](../../../docs/design/execution-timelines.md#admit-and-commit)

## Create, change and remove an HTTPS virtual server

The [complete HTTPS program](../examples/adaptor/https_listener.rb) creates
a pool with one member, a client SSL profile and a virtual server. It uses
one transaction, so the device creates all the objects or none. The program
then reads the objects back, changes them, and removes them.

```sh
ruby bindings/ruby/examples/adaptor/https_listener.rb
```

```text
192.0.2.10:443 shop.example.test -> /Common/192.0.2.21:8080 ratio 1
192.0.2.10:443 store.example.test -> /Common/192.0.2.21:8080 ratio 3
After the removal: /Common/other
```

The first line is the result of the creation. The second line shows the new
site name and the new ratio. The last line has only the pool of another
application, which the program does not change.

The program uses a simulated device. The profile uses the certificate and
key of its parent profile. The program does not install a certificate or a
private key, and no client connects to the virtual server.

## Inspect the planned DNS publication

Run `preview` on the [checkout program](../examples/estate/estate.rb) to
list the steps and their authorities. The [fixture](../../../fixtures/estate/checkout-rehearsal.json)
starts with recorded absence, so the six steps are `create` actions. The
Wide IP publication comes last. Its immediate prerequisite is the DNS A pool.

```sh
ruby bindings/ruby/examples/estate/estate.rb fixtures/estate/checkout-rehearsal.json preview
```

<a id="ruby-checkout-publication-prerequisite"></a>

<!-- example-links: dynamic-ruby-estate -->

```ruby
require "bigip"

# Open an estate from a file. Its devices are only in memory.
estate = BigIP::EstateFixture.new("fixtures/estate/checkout-rehearsal.json")
# Show the last step of the plan, and the objects that it waits for.
publication = estate.preview.last
puts [publication.action, publication.id.authority, publication.id.name].join(" ")
publication.requires.each do |dependency|
  puts "requires #{dependency.authority} #{dependency.name}"
end
# Make sure that nothing blocks the deployment.
check = estate.check
puts "fixture ready: #{check.ready?}"
```

```text
create dns /Common/checkout.example.net
requires dns /Common/checkout-a
fixture ready: true
```

The `dns` key is the [authority](../../../docs/glossary.rst#term-Authority).
The checkout manifest assigns writer `dns-a` to it. `check` verifies the
proposed fixture changes and their inverses against the fixture observations.
When required evidence is missing, inspect `check.blockers` before running
another operation. For connected publication, obtain current device evidence
and verify the serving path and peer convergence before switching DNS.

[EstateFixture#preview](../../../ruby-api/BigIP/EstateFixture.html#method-i-preview) ·
[EstateFixture#check](../../../ruby-api/BigIP/EstateFixture.html#method-i-check) ·
[Checkout placement](../../../docs/design/checkout-workload.md#estate-placement) ·
[Readiness for estate handoff](../../../docs/design/device-onboarding.md#hand-a-ready-device-to-the-estate)

## Preview an estate from authority readers

Use [`BigIP::Estate.preview`](../../../ruby-api/BigIP/Estate.html#method-c-preview)
with a manifest and one primary REST, tmsh or archive driver per authority.
The [complete Ruby example](../examples/estate/connected_preview.rb) opens the
saved SCF for the `east` authority. It uses the manifest from the same
checkout fixture as the rehearsal.

```sh
ruby bindings/ruby/examples/estate/connected_preview.rb \
  fixtures/estate/checkout-rehearsal.json fixtures/estate/checkout.scf
```

The example shows the `already_satisfied` steps from the archive and
`blocked` steps for authorities without a reader. Each failed read gives
the object's identity, error code and delivery.

```ruby
archive = BigIP::ArchiveDriver.new(
  BigIP::Connection.file("fixtures/estate/checkout.scf"), format: :scf
)
preview = BigIP::Estate.preview(manifest, drivers: { "east" => archive }, timeout: 5)
preview.diagnostics.each { |read| puts "#{read.object.authority} #{read.code}" }
```

For a connected authority, pass a primary `RestDriver` or `TmshDriver` and
the `providers:` for its account. The preview reads observations in
dependency order and returns without admitting a run. The timeout
bounds the caller's wait. A read can still finish after that wait.
[Estate placement and evidence](../../../docs/design/estate-definition.md#use-one-estate-definition-across-planning-and-reporting).

## Rehearse checkout publication and rollback

The [checkout program](../examples/estate/estate.rb) uses the
[shared fixture](../../../fixtures/estate/checkout-rehearsal.json). It runs
one LTM writer and one DNS writer in memory.

```sh
ruby bindings/ruby/examples/estate/estate.rb fixtures/estate/checkout-rehearsal.json deploy
ruby bindings/ruby/examples/estate/estate.rb fixtures/estate/checkout-rehearsal.json rollback
```

`deploy` prints `complete` and six successful writes. `rollback` prints
`rolled_back`, refuses the final Wide IP write and restores the five earlier
writes in reverse order:

```text
apply dns /Common/checkout.example.net false
restore dns /Common/checkout-a true
restore dns /Common/checkout-east true
restore east /Common/checkout true
restore east /Common/checkout-backend true
restore east /Common/checkout-tcp true
```

<a id="ruby-estate-plan"></a>

<!-- diagram: linked plan-flow -->

![The plan orders changes by their dependencies. Connected execution needs evidence and qualification for each participant.](../../../docs/guides/plan-flow.svg)

[EstateFixture#rehearse](../../../ruby-api/BigIP/EstateFixture.html#method-i-rehearse) ·
[Interactive checkout timeline](../../../docs/design/diagrams/checkout-timeline.html)

## Evidence for the connected workflows

| Connected goal | Current Ruby exercise and API | Remaining live evidence |
| --- | --- | --- |
| Custom TLS and HTTPS listener | The UCS exercise reads the saved client SSL association. The Ruby `Device` API has no checked certificate and key file installation or removal operation. | Use a qualified native path to install the protected pair, attach it to the client SSL profile and virtual server, and observe HTTPS. Verify the update and the ordered removal of listener, profile and unreferenced assets. Capture client, Configuration utility and exported SCF evidence from the same run. |
| Grouped LTM and BIG-IP DNS | `EstateFixture` checks dependency order and reverses the fixture changes. Ruby exposes the fixture, release planner and read-only estate preview. Grouped execution and ConfigSync require a supported native host. | Verify the explicit writer, peer convergence to its revision, and the expected serving state. Then verify GTM publication and its answer. Capture the inverse or retirement after a refusal. |

[Connected estate contracts](../../../docs/design/layers.md#estate-transactions) ·
[Acceptance evidence](../../../docs/design/acceptance-evidence.md)
