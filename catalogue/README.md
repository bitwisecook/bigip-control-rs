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
- `v21-routes.json` lists the iControl REST routes. The Rust build changes it
  into a compact index.
- `tmm-opcodes.json` names the iRule bytecode instructions. It is a table of
  the profiler, not a part of the catalogue.
- `capabilities.toml` is the capability part: the operations that have
  evidence of a live write.
- `ltm-adaptor.toml` adds reviewed facts of the adaptor to the LTM pack.
- `lists.toml` names the fields that hold a list of words, such as the content
  types that a profile compresses.
- `statistics.toml` is the tmstat part. For each kind with statistics, it
  gives the rows: the REST route, the tmsh command and the tmctl table, with
  the key columns that join a row to an object. For each statistic, it gives
  the sort, the unit, the merge rule and the name in each driver, with a scale
  where a driver gives another unit.
- `errors.toml` is the error part: the retry class of each native step, the
  class of each HTTP status, and each error code with its class, advice and
  message template. `tools/check-errors.py` checks it against the code.
- `roles.toml` is the roles part. For each built-in role, it gives the
  login shells, the device shell, the drivers of statistics, the save scope
  and the operations on each kind that the role can do in its partition.
- `content.toml` gives the content form of each text field with evidence:
  one line, text with line breaks, a script body or the content of a file.
  For each form, it gives the way to send it through tmsh and REST, and the
  change that the device makes to it. A field without evidence keeps one
  line.
- `files.toml` gives the areas of the device: the folder of each, the
  carriers that can write and read it, the REST file routes, and the areas
  that each reader of a file accepts for an administrator and for a role of
  one partition.
- `waf.toml` is the reviewed layer of the WAF part. A pack can add coverage of
  the GUI: a record `gui-control` of the part `waf` for each control of the
  Security menu, with the facts `page`, `control`, `build` and `field`. The
  field is a field ID, such as `asm/policy#enforcement-mode`, or the ID of a
  kind for a control that makes or deletes an object. The tests of
  bigip-adaptor fail on a record that does not resolve. The public catalogue
  has no such record yet, as each one needs a scan or a capture of the pages
  of a device.
- `types/` has one pack for each module, with the types, words and links that
  the REST replies of a device in the lab and F5's public tmsh reference prove.
  `tools/collect-types.py` writes them. `tools/tmsh_reference.py` reads the
  syntax of the reference, `tools/type-links.toml` gives the kinds that an
  option names, and `tools/type-facts.tsv` has the corrections. A type there is
  for reading, and permits no write. A field with `unstated = "unread"` has no
  known default, so a configuration text that does not state it does not prove
  its value. `closed` stands only where the page gives all the words, and the
  default and each word that the lab shows are in them. A `member` record has a
  property in a nested block, such as `ltm/profile/http#explicit-proxy/tunnel-name`.
  Nothing reads the `member` records yet.
- `catalogue.toml` lists the inputs of the compiler, with the origin and the
  scope of each one.

The adaptor build compiles these inputs, and the model and tmsh packs of
`bigip-catalogue` in bigip-conf-tree-rs, into one file with one digest. The
tmsh topic list is the captured layer of the tmsh part there. A reviewed
fact wins over a captured one. Two captured facts that do not agree stop the
build.

A plan can read and change only the fields in the compiled catalogue. To list
them for a generator, run

```
cargo run -p bigip-adaptor --example managed_fields > fields.json
```

The list has the kinds that a plan can create or change. It leaves out a kind
that REST can only show, such as a report. For each kind, the list gives its
fields with the form, the default and the native names. `write` is `change` for
a field that a caller can set at any time, `create` for one that only a new
object takes, and `none` for one that the device sets. A field with `secret`
takes a token. `reviewed` is false for a kind whose fields come only from the
vendor tables.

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
