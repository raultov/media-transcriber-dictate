.PHONY: all fmt fmt-check clippy test test-lib voices doc dupes publish-check check lock help

# Cargo features for every gate. Empty = the default CPU-only build. Not
# `--all-features`: the GPU backends (cuda, vulkan, metal) each need their own
# SDK, and metal only builds on macOS. Example: `make check FEATURES=vulkan`.
FEATURES  ?=
FEAT      := $(if $(FEATURES),--features $(FEATURES),)

# cargo-dupes reads dupes.toml ONLY from the analysed path (no parent lookup)
# and silently passes when it finds none, so the gate refuses to run without it.
DUPES_CFG := dupes.toml

all: check

fmt:
	cargo fmt

fmt-check:
	cargo fmt -- --check

clippy:
	cargo clippy --all-targets $(FEAT) -- -D warnings

# Unit tests, the command-line tests and the ignored-by-default equivalence test.
test:
	cargo test $(FEAT)

# Unit tests only (fast inner loop, not a gate)
test-lib:
	cargo test --lib $(FEAT)

# Not a gate, as only you have the recordings (voice-bench/record.py makes them):
# dictates them with this build, in as long as it took to say them, per model.
MODELS    ?= base,small,large-v3-turbo-q5_0
voices:
	cargo build --release $(FEAT)
	@target=$$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])') \
	  && python3 voice-bench/run.py --binary "$$target/release/media-dictate" --models $(MODELS)

doc:
	cargo doc --no-deps $(FEAT)

dupes:
	@test -x "$$(command -v cargo-dupes)" || (echo "cargo-dupes not found. Installing..." && cargo install cargo-dupes --version 0.2.1 --locked)
	@test -f "$(DUPES_CFG)" || (echo "ERROR: $(DUPES_CFG) missing; cargo-dupes would silently pass without thresholds" && exit 1)
	cargo dupes --path . check

# The crate must package cleanly. --allow-dirty: the gate runs before the
# commit it guards.
publish-check:
	cargo publish --dry-run --allow-dirty --locked

# All gates, in order; stops at the first red one.
check: fmt-check clippy test doc dupes publish-check

# Inside the media-transcriber/ development workspace, cargo uses the
# workspace's Cargo.lock and never updates this one. This re-resolves it in a
# copy outside any workspace, keeping every version that still fits, so CI's
# `--locked` builds match. Run it before committing a dependency change.
lock:
	@tmp=$$(mktemp -d); \
	git ls-files --cached --others --exclude-standard \
	  | while IFS= read -r f; do if [ -e "$$f" ]; then printf '%s\n' "$$f"; fi; done \
	  | tar -cf - -T - | tar -xf - -C "$$tmp" \
	  && (cd "$$tmp" && cargo update --workspace --quiet) \
	  && cp "$$tmp/Cargo.lock" Cargo.lock; \
	status=$$?; rm -rf "$$tmp"; exit $$status

help:
	@echo "make check         - all gates (fmt-check, clippy, test, doc, dupes, publish-check)"
	@echo "make fmt           - auto-format"
	@echo "make test-lib      - unit tests only"
	@echo "make voices        - dictate the recordings in voice-bench/voice, if you have any"
	@echo "make lock          - refresh Cargo.lock outside the development workspace"
	@echo "FEATURES=vulkan    - run any gate on a GPU build"
