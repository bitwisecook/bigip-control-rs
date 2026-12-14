PYTHON ?= python3
DIST ?= dist
PAGES ?= $(DIST)/pages
SOURCE_REF ?= main
TCL_PACKAGE ?= $(DIST)/tcl

.PHONY: tools setup bundle bundle-all tcl docs docs-native clean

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

docs-native: setup
	cargo doc --locked --workspace --no-deps --all-features
	$(PYTHON) scripts/dev/build-wrapper-docs.py "$(PAGES)" --ref "$(SOURCE_REF)" --packs "$(DIST)" --rustdoc --python-docs --tcl-docs --go-docs

clean:
	cargo clean
