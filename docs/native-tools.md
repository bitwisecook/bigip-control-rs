# Build the native manuals

[Manual index](../bindings/README.md)

Run these commands from the repository root unless the command changes
directory. The documentation build uses the same public declarations as the
bindings. Use the examples in the [offline protocol reference](../bindings/protocol/docs/README.md)
as input to any binding.

| Language | Native documentation tool | Entry point and member links |
| --- | --- | --- |
| Rust | `cargo doc --locked --manifest-path Cargo.toml -p bigip-control --no-deps` | `target/doc/bigip_control/index.html`, with separate items and Rustdoc anchors such as `estate/struct.Plan.html#method.build`. |
| Python | Sphinx autosummary and autodoc | [Published Sphinx manual](https://bitwisecook.github.io/bigip-control-rs/python-api/index.html), with a page per public symbol and member anchors such as `api/bigip_control.Graph.html#bigip_control.Graph.pool_links`. |
| Go | `cd bindings/go && go doc -all .` | [Published Go package reference](https://bitwisecook.github.io/bigip-control-rs/go-api/index.html) uses the same Go documentation comments. `go test ./...` checks the native examples. |
| C and C++ | `cd wrapper && doxygen c/Doxyfile` | `doxygen-output/html/index.html` and `cpp_binding.html`. The header and namespace pages link functions and enumerators. |
| Tcl | Tcllib doctools | Use `html` for browser links or `nroff` for the package manpage. |
| Ruby | `cd bindings/ruby && rdoc --main README.rdoc README.rdoc lib/bigip.rb` | `doc/index.html`, with `BigIP/Client.html#method-i-invoke` and `BigIP/BindingError.html`. |
| Java | `cd bindings/java && javadoc -d api src/io/github/bitwisecook/bigip/*.java` | `api/io/github/bitwisecook/bigip/package-summary.html`, with `Client.html#invoke(java.lang.String)`. |
| JavaScript | `cd bindings/js && npx jsdoc -c jsdoc.json -R examples.md -d api-js index.mjs` | `api-js/index.html`, with `BindingError.html` and the `global.html#invoke` entry. |
| TypeScript | `cd bindings/js && npx typedoc --options typedoc.json --out api-ts` | `api-ts/index.html`, with separate interfaces, classes, functions, and alias pages such as `interfaces/Options.html#timeout`. |
| WebAssembly | `cargo doc --manifest-path bindings/wasm/Cargo.toml --target wasm32-unknown-unknown --no-deps` | Rustdoc for the exported function. The [browser guide](../bindings/wasm/README.md) shows the generated ES module initialiser and invocation. |

## Python

Install the binding with `maturin develop --manifest-path
bindings/python/Cargo.toml` in a virtual environment with Sphinx. Sphinx
writes autosummary pages into its source directory, so use a temporary copy.

```sh
sources=$(mktemp -d)
cp -R bindings/python/docs/api. "$sources"
sphinx-build -W -b html "$sources" /tmp/bigip-python-manual
```

## Tcl

With Tcllib on `auto_path`, convert the package manpage. Change the
`-format` value to `nroff` for a portable terminal manpage.

```tcl
package require doctools
doctools::new manual -format html -file bindings/tcl/bigip.man
set source [open bindings/tcl/bigip.man]
puts [manual format [read $source]]
close $source
manual destroy
```

## Build the Rust API reference

Build the whole Pages manual with Rustdoc, the Python Sphinx reference and
per-language ZIPs. [Build prerequisites](build-wrappers.md#build-the-manuals).

```sh
make docs-native
```

Open `dist/pages/rustdoc/bigip_control/index.html` to browse the Rust API.
