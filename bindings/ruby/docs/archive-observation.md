# Read a saved topology in Ruby

Use [BigIP::ArchiveDriver](../../../ruby-api/BigIP/ArchiveDriver.html) to
open a saved configuration as a read-only device. A load gives a
[BigIP::View](../../../ruby-api/BigIP/View.html) with the observations of
that archive.

[Ruby manual](index.md)
· [Archive formats](../../../docs/guides/model-and-archives.md#archive-formats-and-provenance)
· [Observation](../../../docs/glossary.rst#term-Observation)

## Open a file and follow the complete object name

Supply the file and format. The load reads the file and follows the
listed links. Access to an object in the view uses the returned evidence.
It does not refresh the source.

<a id="read-the-checkout-listener"></a>

<!-- example-links: dynamic-ruby-archive -->

```ruby
require "bigip"

driver = BigIP::ArchiveDriver.new(BigIP::Connection.file("fixtures/archive-objects.scf"), format: :scf)
device = BigIP::Adaptor.open({ "archive" => driver }).device("archive")
type = BigIP::Model::Ltm::Virtual
view = device.load(type, follow: ["default_pool.monitor", "rules"])
listener = view.fetch(type, "/Tenant/App/checkout")
puts listener.default_pool.name
```

[BigIP::Device#load](../../../ruby-api/BigIP/Device.html#method-i-load)
· [BigIP::View#fetch](../../../ruby-api/BigIP/View.html#method-i-fetch)
· [BigIP::Observation](../../../ruby-api/BigIP/Observation.html)

<a id="ruby-archive-observation-diagram"></a>

<!-- diagram: linked observation-flow -->

![An explicit load records observations in the view. The archive workflow stops at the view.](../../../docs/guides/observation-flow.svg)

## Inspect the evidence when a value is missing

The bracket getter returns `nil` for confirmed absence and raises
`BigIP::NotLoadedError` when the view cannot answer. `fetch` raises
`BigIP::NotFoundError` for confirmed absence unless you give a fallback block. Use
`field_state("rules").state` before relying on an omitted field. An
`:unset` field has no configured value. An `:unread` field is unresolved.

## Run the complete example

Install the Ruby gem. Run the
[complete script](../examples/adaptor/archive.rb) from the source tree or
unpacked manual:

```sh
ruby bindings/ruby/examples/adaptor/archive.rb scf fixtures/archive-objects.scf
```

Check listener `2001:db8::10%0.443`, pool `/Tenant/App/backend`,
TCP monitor timing `tcp 5 16` and `no rules` for the second listener.

[Archive reference](../../../reference/ruby/archive/index.html)
· [Check and recover a connected change](checked-execution.md)
