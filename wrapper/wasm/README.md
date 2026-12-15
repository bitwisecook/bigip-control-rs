# BIG-IP browser WebAssembly

[API and driver coverage](../rendered/coverage.md)

Build the offline API with the Rust Wasm target and matching wasm-bindgen CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --manifest-path wrapper/wasm/Cargo.toml --target wasm32-unknown-unknown --locked --release --target-dir /tmp/bigip-wasm-build
wasm-bindgen --target web --out-dir dist /tmp/bigip-wasm-build/wasm32-unknown-unknown/release/tcl_bigip_bindings_wasm.wasm
```

Set `CC_wasm32_unknown_unknown` to the pinned wasi-sdk clang if required.
When using the package produced by `make bundle`, initialise the generated
module and pass its invoke export to the browser client.

```js
import init, { invoke } from "@tcl-lsp/bigip-wasm";
import { createBrowserClient } from "@tcl-lsp/bigip-wasm/browser";

await init();
const client = createBrowserClient(invoke);
const policy = client.monitorPolicy("/Common/tcp");
console.log(policy.monitors[0].name);
const destination = client.endpoint("/Common/App/[2001:db8::1%0]:any");
console.log(destination.address, destination.routeDomain, destination.port);
```

The browser client exposes in-memory endpoint parsing, monitor policies,
estate fixtures, rollout plans and profiling. It requires no appliance
credentials.

The module uses the [shared operation table](../README.md#requests-and-responses).
It runs on in-memory data. Build API documentation with
`cargo doc --manifest-path wrapper/wasm/Cargo.toml --target wasm32-unknown-unknown --no-deps`.

## API reference

- [Module initialisation](#big-ip-browser-webassembly)
- [invoke](../rendered/wasm/invoke.md)
- [Operations and error codes](../rendered/protocol/README.md)
