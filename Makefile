PYTHON ?= python3
DIST ?= dist
PAGES ?= $(DIST)/pages
SOURCE_REF ?= main
TCL_PACKAGE ?= $(DIST)/tcl
DOC_TARGET := $(abspath $(or $(CARGO_TARGET_DIR),target))
RUST_API := $(DOC_TARGET)/doc/tcl_bigip_rest.json
REST_REQUESTS := $(DOC_TARGET)/rest-request-coverage.json
REST_HTTPS_REPORTS ?=
REST_HTTPS_ARGS = $(foreach report,$(REST_HTTPS_REPORTS),--rest-https-requests "$(report)")

.PHONY: tools setup bundle bundle-all tcl docs docs-native rust-api rest-request-report coverage-inventory coverage-goal clean

tools:
	$(PYTHON) scripts/dev/package-wrappers.py --tools

setup:
	bash scripts/dev/sync-bigip-conf-rs.sh

bundle:
	$(PYTHON) scripts/dev/package-wrappers.py --out "$(DIST)"

bundle-all:
	$(PYTHON) scripts/dev/package-wrappers.py --strict --out "$(DIST)"

tcl: setup
	$(PYTHON) scripts/dev/package-wrappers.py --tcl-build "$(TCL_PACKAGE)"

docs:
	$(PYTHON) scripts/dev/build-wrapper-docs.py "$(PAGES)" --ref "$(SOURCE_REF)" --packs "$(DIST)"

rust-api: setup
	RUSTC_BOOTSTRAP=1 cargo rustdoc --locked --target-dir "$(DOC_TARGET)" -p tcl-bigip-rest --lib --all-features -- -Z unstable-options --output-format json

rest-request-report: setup
	BIGIP_REST_REQUEST_REPORT="$(REST_REQUESTS)" cargo test --locked --target-dir "$(DOC_TARGET)" -p tcl-bigip-rest --all-features --test appliance catalogue_read_requests_reach_the_scripted_transport

coverage-inventory: rust-api rest-request-report
	$(PYTHON) scripts/dev/wrapper_coverage.py "$(RUST_API)" --rest-requests "$(REST_REQUESTS)" $(REST_HTTPS_ARGS) --out "$(DIST)/coverage/inventory.json"

coverage-goal: rust-api rest-request-report
	$(PYTHON) scripts/dev/wrapper_coverage.py "$(RUST_API)" --rest-requests "$(REST_REQUESTS)" $(REST_HTTPS_ARGS) --require-rest-https-matrix --require-complete

docs-native: rust-api rest-request-report
	cargo doc --locked --workspace --target-dir "$(DOC_TARGET)" --no-deps --all-features
	cargo doc --locked --no-deps --manifest-path wrapper/wasm/Cargo.toml --target-dir "$(DOC_TARGET)" --target wasm32-unknown-unknown
	CARGO_TARGET_DIR="$(DOC_TARGET)" $(PYTHON) scripts/dev/build-wrapper-docs.py "$(PAGES)" --ref "$(SOURCE_REF)" --packs "$(DIST)" --rustdoc --python-docs --tcl-docs --go-docs --extra-native-docs --api-inventory "$(RUST_API)" --rest-requests "$(REST_REQUESTS)" $(REST_HTTPS_ARGS)

clean:
	cargo clean
