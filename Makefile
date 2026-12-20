CARGO ?= cargo
MANIFEST := src-tauri/Cargo.toml
EXE := src-tauri/target/release/lingora.exe

.PHONY: run build test check fmt clippy clean installer installer-cli installer-nsis installer-msi version tag release

VERSION ?=

run:
	$(CARGO) run --manifest-path $(MANIFEST)

build:
	$(CARGO) build --release --manifest-path $(MANIFEST)
	@echo "built $(EXE)"

installer-cli:
	$(CARGO) install tauri-cli --version "^2" --locked

installer:
	cd src-tauri && $(CARGO) tauri build

installer-nsis:
	cd src-tauri && $(CARGO) tauri build --bundles nsis

installer-msi:
	cd src-tauri && $(CARGO) tauri build --bundles msi

test:
	$(CARGO) test --manifest-path $(MANIFEST)

check:
	$(CARGO) check --manifest-path $(MANIFEST)

fmt:
	$(CARGO) fmt --manifest-path $(MANIFEST)

clippy:
	$(CARGO) clippy --manifest-path $(MANIFEST) -- -D warnings

version:
	node scripts/version.mjs bump $(VERSION)

tag:
	node scripts/version.mjs tag --push

release:
	node scripts/version.mjs release $(VERSION)

clean:
	$(CARGO) clean --manifest-path $(MANIFEST)
