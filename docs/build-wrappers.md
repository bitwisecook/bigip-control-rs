# Build and install the BIG-IP wrappers

## Build from source

Use Git with SHA-256 support, Python 3.11 or newer, Make, and stable Rust.
Build on Linux or macOS for the complete native bundle. The Cargo source
archive includes tracked working-tree files and the pinned dependency sources.

```sh
git clone https://github.com/bitwisecook/bigip-control-rs.git
cd bigip-control-rs
make tools
make bundle
```

`make tools` lists the available builders and missing prerequisites. `make
bundle` fetches the pinned configuration repository as a sibling and builds
the packages supported by your installed tools. It reports skipped packages
in the bundle's `manifest.json`. Use `make bundle-all` to require every
package. For a build directory outside the checkout, set `DIST=/path/to/dist`
and an absolute `CARGO_TARGET_DIR` as needed.

Install a C and C++ compiler and archiver for C/C++, Go for the Go module,
JDK 17+ for Java, Ruby and RubyGems for the gem, the Tcl 8.6 and Tcl 9.0 SDKs and Tcllib for the complete Tcl package,
Node and npm for JavaScript, and maturin for the Python wheel. For WebAssembly,
install the Rust target and the wasm-bindgen version reported by `make tools`.
Set `CC_wasm32_unknown_unknown` to a WASM-capable clang if your default clang
lacks that target. Set `BIGIP_TCLSH` to select a specific Tcl interpreter.
The Tcl builder searches for `tclsh9.0` first. It also recognises Tcl 8.6
and 9.1.

```sh
python3 -m pip install 'maturin>=1.16,<2'
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130
```

For just the Rust workspace and bridge, run `make setup`, then
`cargo build --locked --release --workspace --all-features`.

## Build the native Tcl package

On Linux or macOS, install Tcllib and a Tcl SDK with headers, the Tcl stubs
library and `tclConfig.sh`. With both the 8.6 and 9.0 SDKs installed, the
builder emits one binary per Tcl ABI. The Tcl 9.0 binary also loads on 9.1.
An SDK for a single ABI is enough for a local build. Use `BIGIP_TCL86_CONFIG`
and `BIGIP_TCL90_CONFIG` to point to SDKs outside the search path.

```sh
make tcl
tclsh9.0
```

```tcl
lappend auto_path [file normalize dist/tcl]
package require bigip::binding 2.0
```

The packaged TclOO clients use the native extension automatically. The
subprocess JSON protocol remains available by explicitly passing an
executable to `::bigip::Bridge new`.

## Install from a bundle

Download the tarball for your system from a successful
[wrapper build](https://github.com/bitwisecook/bigip-control-rs/actions/workflows/packages.yml)
that was started by hand, because ordinary pushes build only the manuals,
or from an applicable [GitHub release](https://github.com/bitwisecook/bigip-control-rs/releases).
Extract the tarball and put its `bin` directory on `PATH` for the process
wrappers. Use the packages under `packages/`.

| Language | Package and installation |
| --- | --- |
| Rust | Extract the Cargo source archive and run `cargo build --locked --manifest-path bigip-control-rs/Cargo.toml` from the directory containing the extracted sibling repositories. Use the Rust crate through a Cargo path dependency. |
| Python | Run `python3 -m pip install packages/*.whl`. The abi3 wheel supports CPython 3.10+ and uses the native extension. The Linux wheel targets the build host's glibc ABI. |
| Ruby | Run `gem install --local packages/*.gem`, then `require "bigip"`. |
| Tcl | With Tcl 8.6, 9.0 or 9.1 and Tcllib installed, extract the Tcl archive to a directory on `auto_path` or `TCLLIBPATH`, then run `package require bigip::binding`. |
| Java | Add the JAR to your classpath. For the typed `io.github.bitwisecook.bigip.Endpoint` and `Archive` APIs, add `-Djava.library.path=/path/to/packages --enable-native-access=ALL-UNNAMED` to the JVM command. |
| C and C++ | Extract the headers and static library, add the `include` directory to your compiler search path, and link `lib/libbigip-control.a` with `-lpthread -ldl -lm`. The typed destination parser runs in-process. |
| Go | Extract the proxy archive. Set `GOPROXY=file:///absolute/path/to/go-proxy` and `GONOSUMDB=github.com/bitwisecook/bigip-control-rs/bindings/go` for your local module, then run `go get github.com/bitwisecook/bigip-control-rs/bindings/go@v0.1.0`. |
| JavaScript and TypeScript | Run `npm install /path/to/packages/bigip-control-0.1.0.tgz`, substituting the bundle version. Import `bigip-control`. It includes TypeScript declarations. |
| WebAssembly | Install the `bigip-control-wasm-*.tgz` package and import `bigip-control-wasm`. Serve its Wasm file beside the ES module. |

The bundle contains one shared native bridge. C, C++, Go, Java, JavaScript,
TypeScript and Ruby use it for the versioned request API. The typed C, C++
and Java endpoint APIs use the Rust value parser in-process. Their archive readers also run in-process. Python, Tcl
and WebAssembly use the Rust library in-process.

## Build the manuals

Install Pandoc and Graphviz and run `make docs` to build the guides, catalogues
and generated diagrams.
Open `dist/pages/index.html` in a browser. To build the same site as CI,
also install Tcllib, Go, Doxygen, a JDK, Ruby with RDoc, Node.js with npm
and the Rust WebAssembly target. The build runs Rustdoc, Tcllib doctools,
Go's documentation tooling, Sphinx against the installed Python binding,
Doxygen, Javadoc, RDoc, JSDoc and TypeDoc.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install 'sphinx>=8,<9' 'maturin>=1.16,<2'
rustup target add wasm32-unknown-unknown
make setup
maturin develop --locked --manifest-path bindings/python/Cargo.toml
make docs-native
```

Open `dist/pages/tcl-api/index.html` for TclOO and `dist/pages/go-api/index.html` for Go.
Open `dist/pages/python-api/index.html` for the Python API signatures,
class and member links, and search. Sphinx reads the reStructuredText
manual and imports the installed PyO3 module for autodoc. The generated
route and object catalogues link to those API entries. Code examples use
Sphinx, Pandoc or Pygments highlighting where available.

`make coverage-inventory` writes the machine-readable Rust and driver
inventory, the reviewed native binding records and the scripted Rust REST
request checks. `make rest-request-report` runs the catalogue request fixture
on its own. `make coverage-goal`
exits with a failure while any language lacks a record for an item.
The native documentation build also verifies each recorded reference link.

Both targets write a ZIP manual pack for each language under `dist/`.
CI uploads those packs and an archive of the complete site. The main
branch publishes the site when **Settings → Pages → Source** is set to
**GitHub Actions**. [GitHub Pages](https://bitwisecook.github.io/bigip-control-rs/).
See the [manual index](../bindings/README.md) for all language entries.

The stack diagram is checked in as SVG for browsers and offline manual packs.
To regenerate it with Mermaid CLI 12.2.0 after editing the diagram source, run

```sh
mmdc -i docs/guides/management-stack.mmd -o docs/guides/management-stack.svg -b white
```
