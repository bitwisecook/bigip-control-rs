PYTHON ?= python3
DIST ?= dist
PAGES ?= $(DIST)/pages
SOURCE_REF ?= main
TCL_PACKAGE ?= $(DIST)/tcl
DOC_TARGET := $(abspath $(or $(CARGO_TARGET_DIR),target))
RUST_API := $(DOC_TARGET)/doc/bigip_control.json
# bigip-control re-exports the other packages, thus the inventory reads all of them.
# Each package comes after the packages that it uses, because docs-native must keep that order.
RUST_PACKAGES := bigip-planner bigip-adaptor bigip-profiler bigip-estate bigip-orchestrator bigip-journal bigip-secrets bigip-control
RUST_API_PACKAGES := bigip-object bigip-archive bigip-application bigip-call bigip-execution \
	bigip-transport bigip-transport-asm-shell bigip-transport-file bigip-transport-https \
	bigip-transport-shell-over-rest bigip-transport-ssh bigip-driver-archive bigip-driver-rest \
	bigip-driver-tmctl bigip-driver-tmsh bigip-driver-tmstat bigip-driver-tmui $(RUST_PACKAGES)
REST_REQUESTS := $(DOC_TARGET)/rest-request-coverage.json
REST_HTTPS_REPORTS ?=
REST_HTTPS_ARGS = $(foreach report,$(REST_HTTPS_REPORTS),--rest-https-requests "$(report)")

.PHONY: tools setup bundle bundle-all tcl docs docs-native rust-api rest-request-report coverage-inventory coverage-goal clean

tools:
	$(PYTHON) tools/package-bindings.py --tools

setup:
	bash tools/sync-bigip-conf-tree-rs.sh

bundle:
	$(PYTHON) tools/package-bindings.py --out "$(DIST)"

bundle-all:
	$(PYTHON) tools/package-bindings.py --strict --out "$(DIST)"

tcl: setup
	$(PYTHON) tools/package-bindings.py --tcl-build "$(TCL_PACKAGE)"

docs:
	$(PYTHON) tools/build-binding-docs.py "$(PAGES)" --ref "$(SOURCE_REF)" --packs "$(DIST)"

rust-api: setup
	RUSTC_BOOTSTRAP=1 RUSTDOCFLAGS="-Z unstable-options --output-format json" cargo doc --locked --target-dir "$(DOC_TARGET)" --no-deps --lib --all-features $(addprefix -p ,$(RUST_API_PACKAGES))

rest-request-report: setup
	BIGIP_REST_REQUEST_REPORT="$(REST_REQUESTS)" cargo test --locked --target-dir "$(DOC_TARGET)" -p bigip-driver-rest --test routes catalogue_read_requests_reach_the_scripted_transport

coverage-inventory: rust-api rest-request-report
	$(PYTHON) tools/binding_coverage.py "$(RUST_API)" --rest-requests "$(REST_REQUESTS)" $(REST_HTTPS_ARGS) --out "$(DIST)/coverage/inventory.json"

coverage-goal: rust-api rest-request-report
	$(PYTHON) tools/binding_coverage.py "$(RUST_API)" --rest-requests "$(REST_REQUESTS)" $(REST_HTTPS_ARGS) --require-rest-https-matrix --require-complete

docs-native: rust-api rest-request-report
	# Rustdoc links to another package only if its pages exist. Thus write these
	# packages in order, and do not write them again with the other packages.
	for package in $(RUST_PACKAGES); do \
		cargo doc --locked --target-dir "$(DOC_TARGET)" --no-deps --all-features -p $$package || exit 1; \
	done
	cargo doc --locked --workspace $(addprefix --exclude ,$(RUST_PACKAGES)) --target-dir "$(DOC_TARGET)" --no-deps --all-features
	cargo doc --locked --no-deps --manifest-path bindings/wasm/Cargo.toml --target-dir "$(DOC_TARGET)" --target wasm32-unknown-unknown
	CARGO_TARGET_DIR="$(DOC_TARGET)" $(PYTHON) tools/build-binding-docs.py "$(PAGES)" --ref "$(SOURCE_REF)" --packs "$(DIST)" --rustdoc --python-docs --tcl-docs --go-docs --extra-native-docs --api-inventory "$(RUST_API)" --rest-requests "$(REST_REQUESTS)" $(REST_HTTPS_ARGS)

clean:
	cargo clean
