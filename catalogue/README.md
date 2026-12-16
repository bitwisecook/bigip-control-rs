# Catalogue

The generated manuals combine the v21 route catalogue and public F5 property
metadata. Route availability and field shapes can vary by build, module
and credential.

- `rest-property-metadata.json.gz` stores field names, types, defaults,
  required flags and access flags derived from the public F5 property
  tables. Refresh it with `python3 tools/collect-rest-properties.py`.
  It contains metadata from 881 of the 883 vendor reference pages linked
  from the catalogue. Field tables appear where the vendor reference supplies them.
- `ltm-virtual-fields.toml` explains each row in the public virtual-server
  property table and identifies rows where the vendor leaves semantics
  unspecified.
- `tmsh-v17-topics.tsv` stores public topic titles and links from the F5
  Sphinx inventory.
- `v21-routes.json` lists the iControl REST routes that a device or a public F5
  document confirms. The Rust build turns it into a compact index.
- `tmm-opcodes.json` names the iRule bytecode instructions.

Two files in [`bindings`](../bindings/README.md) use these sources.
`coverage.toml` maps inventory IDs to native member pages, runnable
examples and fixture tests. `scenarios.toml` defines estate scenario
diagrams from shared topology fixtures and language-specific captions.

`make docs` renders the manuals from these inputs without fetching the
vendor website. The full vendor definitions remain linked from the pages.

The strict `make coverage-goal` check reports gaps against the compiled
Rust API, indexed REST methods and tmsh topics, and the archive
projections. Catalogue entries alone do not count as callable coverage.

Run `python3 tools/audit-catalogue-inputs.py /path/to/local/inventories`
to check the published routes against local advertised, documented and
template TSV inventories. Concrete advertised paths can match a
parameterised catalogue route. The command reports unspecified methods
separately, fails if known entries are missing, and prints aggregate counts.
