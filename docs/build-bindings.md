# Build and install the BIG-IP bindings

## Build from source

You must have Git with SHA-256 support, Python 3.11 or newer, Make, and stable
Rust. For the complete native bundle, build on Linux or macOS. The Cargo
source archive includes the tracked files of the working tree and the pinned
dependency sources.

```sh
git clone https://github.com/bitwisecook/bigip-control-rs.git
cd bigip-control-rs
make tools
make bundle
```

`make tools` lists the available builders and the missing prerequisites.

`make bundle` gets the pinned configuration repository as a sibling. Then it
builds the packages that your installed tools support. The `manifest.json`
file of the bundle lists the packages that it did not build. To stop the build
if a package is missing, use `make bundle-all`.

To build in a directory outside the checkout, set `DIST=/path/to/dist`. If
necessary, also set an absolute `CARGO_TARGET_DIR`.

Install the tools for the packages that you want to build:

| Package | Tools |
| --- | --- |
| C and C++ | A C and C++ compiler and an archiver |
| Go | Go and a C compiler |
| Java | JDK 21+ |
| Kotlin | The tools for Java, and `kotlinc` |
| Swift | Swift 6 and a C compiler |
| Ruby | Ruby with its headers, RubyGems, Make and a C compiler |
| Tcl | The Tcl 8.6 and Tcl 9.0 SDKs and Tcllib, for the complete package |
| JavaScript | Node with its headers, npm and a C compiler |
| Python | maturin |
| WebAssembly | The Rust target, and the wasm-bindgen version that `make tools` reports |

If your default clang does not have the WebAssembly target, set
`CC_wasm32_unknown_unknown` to a clang that has it. To select a specific Tcl
interpreter, set `BIGIP_TCLSH`. The Tcl builder looks for `tclsh9.0` first. It
also recognises Tcl 8.6 and 9.1.

```sh
python3 -m pip install 'maturin>=1.16,<2'
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130
```

To build only the Rust workspace and the bridge, run `make setup`. Then run
`cargo build --locked --release --workspace --all-features`.

## Native modules for your own driver

Ruby, JavaScript and TypeScript always use a native module. A driver that you write in
Go also needs one, which calls your code. The modules are for one system and
processor, and the packages in a bundle contain them. The other drivers do not need a
module.

For another platform, or to use the source tree, build the C library and then
the module:

```sh
cargo build --locked --release -p bigip-control-c
python3 tools/ruby_binding.py target/release/libbigip_control_c.a
python3 tools/node_binding.py target/release/libbigip_control_c.a
cp target/release/libbigip_control_c.a bindings/go/adaptor/native/libbigip-control.a
```

- **Ruby** needs one module for each minor version, such as 3.4. The gem has the
  modules for the interpreters in `BIGIP_RUBIES`, which is a list of paths as in
  `PATH`. The default is `ruby`. Ruby 2.6 and later can build a module.
- **Node.js** needs one module for all versions from 22. If the builder does not
  find `node_api.h`, set `BIGIP_NODE_HEADERS` to its folder.
- **Go** needs cgo and a C compiler to build your program. To use a library that
  is not in the package, put `libbigip-control.a` in a folder, and set
  `CGO_LDFLAGS` to `-L` and the path of that folder. Go does not detect a change
  of the library, so use `go build -a` after you replace it.

To put a module in another folder, give the folder as the second argument of the
Python programs.

Your driver uses its own TLS library. A BIG-IP in FIPS mode refuses a client that
does not have the TLS 1.2 extension *extended master secret*. The curl and the Ruby
of macOS do not have it, so a driver that uses them cannot connect to such a
device. Use a build with OpenSSL 1.1.0 or later. The drivers of the library do
not have this limit.

## Build the native Tcl package

On Linux or macOS, install Tcllib and a Tcl SDK. The SDK must have the
headers, the Tcl stubs library and `tclConfig.sh`. If the 8.6 and 9.0 SDKs are
both installed, the builder makes one binary for each Tcl ABI. The Tcl 9.0
binary also loads on 9.1.

For a local build, an SDK for one ABI is sufficient. If an SDK is not in the
search path, set `BIGIP_TCL86_CONFIG` or `BIGIP_TCL90_CONFIG` to its location.

```sh
make tcl
tclsh9.0
```

```tcl
lappend auto_path [file normalize dist/tcl]
package require bigip::binding 2.0
```

The packaged TclOO clients use the native extension automatically. To use the
subprocess JSON protocol instead, give an executable to `::bigip::Bridge new`.

## Install from a bundle

Download the tarball for your system from an applicable
[GitHub release](https://github.com/bitwisecook/bigip-control-rs/releases).
You can also use a successful
[binding build](https://github.com/bitwisecook/bigip-control-rs/actions/workflows/packages.yml)
that contains packages. Some of those builds contain only the manuals.

Extract the tarball and use the packages in `packages/`. For the process
bindings, put the `bin` directory of the tarball on `PATH`.

| Language | Package and installation |
| --- | --- |
| Rust | Extract the Cargo source archive. From the directory that contains the extracted sibling repositories, run `cargo build --locked --manifest-path bigip-control-rs/Cargo.toml`. Use the Rust crate through a Cargo path dependency. |
| Python | Run `python3 -m pip install packages/*.whl`. The abi3 wheel supports CPython 3.11+ and uses the native extension. The Linux wheel targets the glibc ABI of the build host. |
| Ruby | Run `gem install --local packages/*.gem`, then `require "bigip"`. The gem is for the platform of the bundle. |
| Tcl | Install Tcl 8.6, 9.0 or 9.1 and Tcllib. Extract the Tcl archive to a directory on `auto_path` or `TCLLIBPATH`. Then run `package require bigip::binding`. |
| Java | Add the JAR to your classpath. For all classes except `Client`, add `-Djava.library.path=/path/to/packages --enable-native-access=ALL-UNNAMED` to the JVM command. |
| Kotlin | Install the Java package. Then add `bigip-control-*-kotlin.jar`, `kotlin-stdlib` and `kotlinx-coroutines-core-jvm` to your classpath. |
| Swift | Extract the `bigip-control-*-swift.tar.gz` archive. In your `Package.swift`, add `.package(name: "BigipControl", path: "/path/to/bigip-control-swift/swift")`. The archive contains the C headers and the static library. SwiftPM does not accept its linker flag from a dependency by URL. |
| C and C++ | Extract the headers and the static library. Add the `include` directory to the search path of your compiler. Link `lib/libbigip-control.a` with `-lpthread -ldl -lm` on Linux. On macOS add `-framework Security -framework CoreFoundation -framework SystemConfiguration`. The typed API and offline JSON protocol run in your process. |
| Go | Extract the proxy archive. For your local module, set `GOPROXY=file:///absolute/path/to/go-proxy` and `GONOSUMDB=github.com/bitwisecook/bigip-control-rs/bindings/go`. Then run `go get github.com/bitwisecook/bigip-control-rs/bindings/go@v0.1.0`. |
| JavaScript and TypeScript | Run `npm install /path/to/packages/bigip-control-0.1.0.tgz` with the version of your bundle. Import `bigip-control`. It includes TypeScript declarations. |
| WebAssembly | Install the `bigip-control-wasm-*.tgz` package and import `bigip-control-wasm`. Serve its Wasm file beside the ES module. |

A native library and its binding must come from the same bundle. Each binding
checks the version of the ABI when it loads the library, and an old library gives
the error `bigip.abi.version`.

The bundle contains one shared native bridge. The bindings use the Rust code
in three ways:

- **Versioned requests.** The current Go module calls the native library through cgo. The legacy C, C++ and Java request clients use the bridge.
- **Native module.** Go uses the Rust library in the same process for a driver that you
  write.
- **In process.** Python, Ruby, Tcl, JavaScript, TypeScript and WebAssembly use the Rust
  library in the same process. The typed C, C++ and Java endpoint APIs use the Rust value parser
  in the same process. Their archive readers also run in the same process.

## Build the manuals

To build the guides, the catalogues and the generated diagrams, install Pandoc
and Graphviz and run `make docs`. Then open `dist/pages/index.html` in a
browser.

To build the full site with the native API references, also install these
tools:

- Tcllib, Go, Doxygen and a JDK
- Ruby with RDoc, and Node.js with npm
- The Rust WebAssembly target

The full build runs Rustdoc, Tcllib doctools, the Go documentation tools,
Sphinx, Doxygen, Javadoc, RDoc and TypeDoc. Sphinx reads the installed
Python binding.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install 'sphinx>=8,<9' 'maturin>=1.16,<2'
rustup target add wasm32-unknown-unknown
make setup
maturin develop --locked --manifest-path bindings/python/Cargo.toml
make docs-native
```

Open `dist/pages/tcl-api/index.html` for TclOO and
`dist/pages/go-api/index.html` for Go. Open `dist/pages/python-api/index.html`
for the Python API signatures, the class and member links, and search.

Sphinx reads the reStructuredText manual and imports the installed PyO3 module
for autodoc. The generated route and object catalogues link to those API
entries. Code examples use the colours of Sphinx, Pandoc or Pygments where
they are available. The build also examines each recorded reference link.

`make docs` and `make docs-native` write a ZIP manual pack for each language
under `dist/`. `make coverage-inventory` writes a machine-readable inventory
of the Rust API, the drivers and the native binding records.

You can also read the published manuals on
[GitHub Pages](https://bitwisecook.github.io/bigip-control-rs/). See the
[manual index](../bindings/README.md) for all language entries.

The manuals render the linked management stack diagram from its Graphviz
source. Update the SVG for Markdown viewers after you change the source.

```sh
dot -Tsvg docs/guides/management-stack.dot -o docs/guides/management-stack.svg
```
