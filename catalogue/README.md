# Catalogue

The generated manuals combine the v21 route catalogue and the public F5
property metadata. The BIG-IP build, the modules and the credentials can
change which routes are available and the shapes of the fields.

- `rest-property-metadata.json.gz` contains field names, types, defaults,
  required flags and access flags. They come from the public F5 property
  tables. The file has metadata from 881 of the 883 vendor reference pages
  that the catalogue links to. The manuals show a field table where the vendor
  reference supplies one. To refresh the file, run
  `python3 tools/collect-rest-properties.py`.
- `ltm-virtual-fields.toml` explains each row in the public property table of
  the virtual server. It also identifies the rows where the vendor does not
  specify the semantics.
- `tmsh-v17-topics.tsv` contains public topic titles and links from the F5
  Sphinx inventory.
- `v21-routes.json` lists the iControl REST routes. The Rust build changes it
  into a compact index.
- `tmm-opcodes.json` names the iRule bytecode instructions.

Two files in [`bindings`](../bindings/README.md) use these sources:

- `coverage.toml` maps inventory IDs to native member pages, runnable examples
  and fixture tests.
- `scenarios.toml` defines estate scenario diagrams from shared topology
  fixtures and a caption for each language.

`make docs` renders the manuals from these inputs, and does not read the
vendor website. The pages link to the full vendor definitions.

A catalogue entry alone does not show that a binding can call the route.

To compare the published routes with your own inventories, run
`python3 tools/audit-catalogue-inputs.py /path/to/local/inventories`. The
inventories are TSV files of advertised, documented and template routes. A
concrete advertised path can match a catalogue route that has parameters. The
command reports unspecified methods separately and prints total counts. It
fails if known entries are missing.
