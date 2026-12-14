# Endpoint reference sources

The generated manuals combine the v21 route catalogue, recorded method
evidence and public vendor field metadata. Those sources answer different
questions. A documented field is not proof that a particular appliance
returns it, and an exercised method can have returned an error.

- `rest-property-metadata.json.gz` stores field names, types, defaults,
  required flags and access flags derived from the public F5 property
  tables. Refresh it with `python3 scripts/dev/collect-rest-properties.py`.
  It contains metadata from 881 of the 883 vendor reference pages linked
  from the catalogue. The remaining routes keep their recorded evidence.
- `ltm-virtual-fields.toml` explains each row in the public virtual-server
  property table and identifies rows where the vendor leaves semantics
  unspecified.
- `tmsh-v17-topics.tsv` stores public topic titles and links from the F5
  Sphinx inventory.

`make docs` renders the manuals from these inputs without fetching the
vendor website. The full vendor definitions remain linked from the pages.
