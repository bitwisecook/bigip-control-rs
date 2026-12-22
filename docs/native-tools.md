# Build the native manuals

[Manual index](../bindings/README.md)

Run these commands from the repository root, unless the command changes
directory. The documentation build uses the same public declarations as the
bindings. You can use the examples in the
[offline protocol reference](../bindings/protocol/docs/README.md) as input to
any binding.

| Language | Native documentation tool | Entry point and member links |
| --- | --- | --- |
| Rust | `cargo doc --locked --workspace --no-deps` | `target/doc/bigip_control/index.html`, with separate items and Rustdoc anchors such as `estate/struct.Plan.html#method.build`. |
| Python | Sphinx autosummary and autodoc | [Published Sphinx manual](https://bitwisecook.github.io/bigip-control-rs/python-api/index.html), with a page for each public symbol and member anchors such as `api/bigip_control.Graph.html#bigip_control.Graph.pool_links`. |
| Go | `cd bindings/go && go doc -all ./adaptor/native`, or the folder of another layer package | The [published Go package reference](https://bitwisecook.github.io/bigip-control-rs/go-api/index.html) uses the same Go documentation comments. It has a folder for each layer package, such as `go-api/adaptor/native/Adaptor.html`. `go test ./...` runs the native examples. |
| C and C++ | `cd bindings && doxygen c/Doxyfile` | `doxygen-output/html/index.html` and `cpp_binding.html`. The header and namespace pages link functions and enumerators. |
| Tcl | Tcllib doctools | Use `html` for browser links or `nroff` for the package manpage. |
| Ruby | `cd bindings/ruby && rdoc --main README.rdoc README.rdoc lib/bigip.rb` | `doc/index.html`, with `BigIP/Adaptor.html#method-c-open` and `BigIP/BindingError.html`. |
| Java | `cd bindings/java && javadoc --snippet-path examples -d api $(find src -name '*.java')` | `api/io/github/bitwisecook/bigip/package-summary.html`, with `Client.html#invoke(java.lang.String)`. |
| JavaScript | `cd bindings/js && npx jsdoc -c jsdoc.json -R examples.md -d api-js` | `api-js/index.html`, with `BindingError.html` and the `global.html#invoke` entry. `jsdoc.json` names the modules. |
| TypeScript | `cd bindings/js && npx typedoc --options typedoc.json --out api-ts` | `api-ts/index.html`, with separate interfaces, classes, functions, and alias pages such as `interfaces/Options.html#timeout`. |
| WebAssembly | `cargo doc --manifest-path bindings/wasm/Cargo.toml --target wasm32-unknown-unknown --no-deps` | Rustdoc for the exported function. The [browser guide](../bindings/wasm/README.md) shows how to initialise and call the generated ES module. |

## Python

In a virtual environment with Sphinx, run
`maturin develop --manifest-path bindings/python/Cargo.toml` to install the
binding. Sphinx writes autosummary pages into its source directory, so use a
temporary copy.

```sh
sources=$(mktemp -d)
cp -R bindings/python/docs/api. "$sources"
sphinx-build -W -b html "$sources" /tmp/bigip-python-manual
```

## Tcl

With Tcllib on `auto_path`, convert the package manpage. For a portable
terminal manpage, change the `-format` value to `nroff`.

```tcl
package require doctools
doctools::new manual -format html -file bindings/tcl/bigip.man
set source [open bindings/tcl/bigip.man]
puts [manual format [read $source]]
close $source
manual destroy
```

## Build the Rust API reference

This command builds the full Pages manual. It includes Rustdoc, the Python
Sphinx reference and a ZIP file for each language. First, install the
[build prerequisites](build-bindings.md#build-the-manuals).

```sh
make docs-native
```

To read the Rust API, open `dist/pages/rustdoc/bigip_control/index.html`.
