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
- `documents/do.json` has the type of each property of a Declarative Onboarding
  document. `tools/collect-document-schema.py` writes it from the schema that F5
  publishes, from its map of the native properties, and from `documents/do.toml`,
  which has the reviewed links, units and secrets.
- `v21-routes.json` lists the iControl REST routes. The Rust build changes it
  into a compact index.
- `tmm-opcodes.json` names the iRule bytecode instructions. It is a table of
  the profiler, not a part of the catalogue.
- `capabilities.toml` is the capability part: the operations that have
  evidence of a live write. A deployment through AS3 (`deploy@VERSION` or
  `deploy-application@VERSION`) gets a record only together with
  `restore@VERSION` and `remove@VERSION` for the same build, and only after two
  or more changes of a tenant that exists.
- `ltm-adaptor.toml` adds reviewed facts of the adaptor to the LTM pack.
- `lists.toml` names the fields that hold a list of words, such as the content
  types that a profile compresses.
- `monitor-variables.toml` describes the variables that a monitor gives to its program.
- `owned-objects.toml` names the fields that hold objects which the device makes below
  an object, such as the active firewall rules of a self IP.
- `snmp-defaults.toml` has the defaults that tmsh leaves out of the entries of SNMP.
- `times.toml` names the fields that hold a point in time.
- `accounts.toml` names the fields that say which account did something.
- `policy-rules.toml` gives forms to the conditions and the actions of a rule of
  an LTM policy.
- `statistics.toml` is the tmstat part. For each kind with statistics, it
  gives the rows: the REST route, the tmsh command and the tmctl table, with
  the key columns that join a row to an object. For each statistic, it gives
  the sort, the unit, the merge rule and the name in each driver, with a scale
  where a driver gives another unit.
- `statistics-lab.toml` has the same for the kinds whose REST rows a lab device
  showed. `tools/collect-statistics.py` writes it.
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
  option names, and `tools/type-facts.tsv` has the corrections. A `reviewed` row
  there lets in a new property of a kind that a reviewed pack describes, after
  its owner compared it with the page and the lab. Without that row, a property
  that the REST tables give has `unproven-write`: programs can read it, and the
  preview refuses a change. A type in these packs is for reading, and permits no
  write. A field with `unstated = "unread"` has no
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

## The documents of the engines

`documents/` has the types of a whole document for each engine, such as an AS3
declaration. They are not an input of the compiler and do not change the digest
of the catalogue. The module `document` of `bigip-application` reads them. It
checks a document and follows the links in it.

| File | Source | Licence of the source |
| --- | --- | --- |
| `as3.json` | The AS3 3.56.0 schemas that F5 publishes, for a tenant and for one application | Apache-2.0 |
| `as3-settings.json` | The schema of the AS3 settings, from the same version | Apache-2.0 |
| `as3.review.json` | The facts that the schema leaves out. Each one has its reason | |
| `fast.json` | The FAST 1.26.0 API, and the parameters of each template that F5 supplies | Apache-2.0 |
| `fast.review.json` | The facts that this API leaves out | |
| `do.json` | The Declarative Onboarding 1.47.0 schemas and `src/lib/configItems.json` that F5 publishes | Apache-2.0 |
| `do.toml` | The links, units and secrets of DO, and the native fields that F5's map does not have, reviewed by hand | |
| `iapps.json` | The REST and tmsh references of F5 for the service and the template of an application | Facts only |
| `iapps-lx.json` | The block reference of F5 for iApps LX, and our lab results | Facts only |
| `declarative-api.json` | The quick start of F5 for the Declarative API | Facts only |

The last three are written by hand, because F5 gives no schema for them. The
others name the address, the commit and the SHA-256 of their source. A file has the
names, types, words, limits, defaults and links, and no text of the source. To
make one of these again, get the source at that commit:

```
python3 tools/import-document-schema.py as3-schema.json \
    --engine as3 --version 3.56.0 --origin <address with the commit> \
    --more Per_App=per-app-schema.json \
    --review catalogue/documents/as3.review.json > catalogue/documents/as3.json
```

FAST has its API in YAML, and each template has a schema of its own. Another
tool first makes one JSON Schema of them:

```
npm install --prefix fast-core @f5devcentral/f5-fast-core@0.26.0 --ignore-scripts
node tools/collect-fast-schema.cjs fast-core f5-appsvcs-templates > fast-schema.json
python3 tools/import-document-schema.py fast-schema.json \
    --engine fast --version 1.26.0 --origin <address with the commit> \
    --root FastApplicationDefinition FastApplicationDefinitionList \
    --also Task Settings Info <each other reply> \
    --review catalogue/documents/fast.review.json > catalogue/documents/fast.json
```

The result for DO also says which native objects a class sets (`objects`) and
which native field a property sets (`field`). `flag` and `as` have the words of
the device. DO changes some values: `join` is the text between the entries of a
list, `divide` is the divisor of a number, and `cut` is the first character that
the device does not get. `packed` marks a value inside another text.

DO has a tool of its own, because its schema has another form. The second
command makes the Rust types of the document from the first result:

```
python3 tools/collect-document-schema.py f5-declarative-onboarding
python3 tools/generate-document-classes.py
```

A second tool makes the Rust types of DO, AS3 and FAST from these files, one type
for each class and each block. Run it after a change of a file:

```
python3 tools/generate-document-classes.py
```

To check your own documents:

```
cargo run -p bigip-application --example check_documents -- \
    catalogue/documents/as3.json my-declaration.json
```

## The inputs of the manuals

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
