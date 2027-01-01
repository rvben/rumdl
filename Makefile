.PHONY: build test clean fmt check doc doc-check dev-install setup-mise dev-setup dev-verify build-static-linux-x64 build-static-linux-arm64 build-static-all docker-binaries docker-binaries-release docker-binfmt docker-builder docker-build docker-verify docker-push schema check-schema sync-code-block-tools check-code-block-tools test-code-block-tools check-versions benchmark benchmark-run benchmark-chart bench-codspeed bench-codspeed-build bench-codspeed-run lint-actions lint-actions-all fuzz fuzz-long fuzz-reflow fuzz-sentence-layout fuzz-seed-corpus reflow-sweep check-links docs-check docs-sanitize docs-sanitize-test docs-sitemap docs-sitemap-test docs-benchmark-test docs-playground docs-smoke docs-descriptions docs-discoverability docs-analytics docs-search-test docs-site sync-rule-docs check-rule-docs test-release-scripts test-dependency-scripts release-patch release-minor release-major test-idempotency test-doc test-doc-completeness fuzz-all check-fuzz audit msrv-check smoke-wasi parity

# Local builds and test suites run one at a time across all checkouts, on half
# the CPUs; scripts/heavy_job.py explains how. CI runners are not shared, so
# there, and where Python is missing, the commands run directly.
HEAVY := $(if $(CI),,$(if $(shell command -v python3 2>/dev/null),python3 scripts/heavy_job.py))
HEAVY_TESTS := $(if $(HEAVY),$(HEAVY) --tests)

# Development environment setup
setup-mise:
	@echo "Checking if mise is installed..."
	@command -v mise >/dev/null 2>&1 || { \
		echo "mise is not installed. Installing mise..."; \
		curl https://mise.run | sh; \
		echo 'eval "$$(~/.local/bin/mise activate bash)"' >> ~/.bashrc; \
		echo 'eval "$$(~/.local/bin/mise activate zsh)"' >> ~/.zshrc; \
		echo ""; \
		echo "mise installed! Please run:"; \
		echo "  source ~/.bashrc  # or source ~/.zshrc"; \
		echo "Then run 'make dev-setup' to continue"; \
		exit 1; \
	}
	@echo "mise is installed at: $$(which mise)"

dev-setup: setup-mise
	@echo "Installing development environment with mise..."
	mise install
	@echo ""
	@echo "Development environment setup complete!"
	@echo "Run 'make dev-verify' to verify the installation"

dev-verify:
	@echo "Verifying development environment..."
	@echo "===================="
	@echo "Rust version: $$(rustc --version)"
	@echo "Cargo version: $$(cargo --version)"
	@echo "Python version: $$(python --version)"
	@echo "cargo-nextest: $$(cargo nextest --version 2>/dev/null || echo 'not installed')"
	@echo "maturin: $$(maturin --version 2>/dev/null || echo 'not installed')"
	@echo "cargo-binstall: $$(cargo binstall --version 2>/dev/null || echo 'not installed')"
	@echo "===================="

build:
	$(HEAVY) cargo build --release

# Build the CLI for WASI (wasm32-wasip1-threads). The `wasi` feature drops the
# native LSP/tokio/jemalloc stack. Run in CI so wasm support can't silently regress.
build-wasi:
	rustup target add wasm32-wasip1-threads 2>/dev/null || true
	cargo build --target wasm32-wasip1-threads --no-default-features --features wasi

# Build the browser/npm wasm package (wasm32-unknown-unknown via wasm-pack).
# Identical command to the release pipeline so local == CI == release; requires
# wasm-pack on PATH. Run in CI so the browser build can't silently regress.
build-wasm:
	rustup target add wasm32-unknown-unknown 2>/dev/null || true
	wasm-pack build --target web --no-default-features --features wasm

# Exercise the npm/browser API against the generated JavaScript and WebAssembly.
.PHONY: test-wasm-package test-wasm-performance
test-wasm-package: build-wasm
	node --test scripts/wasm_package_test.mjs

test-wasm-performance: build-wasm
	RUMDL_WASM_PERF=1 node --test scripts/wasm_package_test.mjs

# Run the wasm binding host tests (native target, `wasm` feature). These exercise
# the JS-facing column/offset conversion and config parsing in src/wasm.rs, which
# the default test suite skips because wasm.rs is feature-gated. Run in CI so a
# regression in the browser/npm surface can't slip past the build-only check.
test-wasm:
	cargo test --features wasm --lib wasm::

# Static binary builds for Linux (musl)
build-static-linux-x64:
	@echo "Building static Linux x86_64 binary..."
	rustup target add x86_64-unknown-linux-musl 2>/dev/null || true
	mise exec -- cargo zigbuild --release --target x86_64-unknown-linux-musl
	@echo "Static binary built at: target/x86_64-unknown-linux-musl/release/rumdl"

build-static-linux-arm64:
	@echo "Building static Linux ARM64 binary..."
	rustup target add aarch64-unknown-linux-musl 2>/dev/null || true
	mise exec -- cargo zigbuild --release --target aarch64-unknown-linux-musl
	@echo "Static binary built at: target/aarch64-unknown-linux-musl/release/rumdl"

build-static-all: build-static-linux-x64 build-static-linux-arm64
	@echo "All static Linux binaries built successfully"

# Container image (ghcr.io). The Docker build context is a staging directory
# holding prebuilt static musl binaries at binaries/<arch>/rumdl. CI populates
# it from release artifacts; `make docker-binaries` populates it from local
# cargo-zigbuild builds. VERSION defaults to the Cargo.toml version; CI passes
# the release tag explicitly.
#
# Two image flavours, both Dockerfile targets: scratch (binary only) owns
# the bare tags (:VERSION, :latest); alpine (binary on an Alpine base, with
# a shell for CI runners such as GitLab) gets suffixed tags
# (:VERSION-alpine, :alpine).
DOCKER_IMAGE ?= ghcr.io/rvben/rumdl
DOCKER_CONTEXT ?= target/docker
DOCKER_PLATFORMS ?= linux/amd64,linux/arm64
DOCKER_FLAVORS ?= scratch alpine
ALPINE_VERSION ?= 3.24
VERSION ?= $(shell awk -F '"' '/^version/ { print $$2; exit }' Cargo.toml)
REVISION ?= $(shell git rev-parse HEAD)

docker-binaries: build-static-all
	mkdir -p $(DOCKER_CONTEXT)/binaries/amd64 $(DOCKER_CONTEXT)/binaries/arm64
	cp target/x86_64-unknown-linux-musl/release/rumdl $(DOCKER_CONTEXT)/binaries/amd64/rumdl
	cp target/aarch64-unknown-linux-musl/release/rumdl $(DOCKER_CONTEXT)/binaries/arm64/rumdl
	cp LICENSE $(DOCKER_CONTEXT)/binaries/amd64/LICENSE
	cp LICENSE $(DOCKER_CONTEXT)/binaries/arm64/LICENSE
	@echo "Docker build context staged at: $(DOCKER_CONTEXT)"

# Stage the latest *released* musl binaries into the build context, without
# compiling anything. Lets CI (and a workstation without a musl toolchain)
# validate the Dockerfile and make wiring in seconds on every push, so image
# regressions surface before release time. `gh` needs GH_TOKEN in CI.
docker-binaries-release:
	rm -rf $(DOCKER_CONTEXT)/dl
	mkdir -p $(DOCKER_CONTEXT)/dl $(DOCKER_CONTEXT)/binaries/amd64 $(DOCKER_CONTEXT)/binaries/arm64
	gh release download --repo rvben/rumdl --pattern 'rumdl-*-unknown-linux-musl.tar.gz' --dir $(DOCKER_CONTEXT)/dl --clobber
	tar -xzf $(DOCKER_CONTEXT)/dl/rumdl-*-x86_64-unknown-linux-musl.tar.gz -C $(DOCKER_CONTEXT)/binaries/amd64
	tar -xzf $(DOCKER_CONTEXT)/dl/rumdl-*-aarch64-unknown-linux-musl.tar.gz -C $(DOCKER_CONTEXT)/binaries/arm64
	cp LICENSE $(DOCKER_CONTEXT)/binaries/amd64/LICENSE
	cp LICENSE $(DOCKER_CONTEXT)/binaries/arm64/LICENSE
	@echo "Docker build context staged at: $(DOCKER_CONTEXT) (latest release binaries)"

# Register QEMU binfmt handlers so non-native image platforms can run.
# Needed on bare-Linux hosts (CI runners); Docker Desktop ships emulation
# already, where this is a harmless no-op.
docker-binfmt:
	docker run --privileged --rm tonistiigi/binfmt --install all

# Multi-platform builds need a docker-container buildx builder; the default
# `docker` driver cannot assemble a multi-arch manifest. Created on demand,
# identically on a workstation and in CI. DOCKER_BUILDER is overridable so a
# pre-provisioned builder (e.g. one allowed to push to a local registry for
# an end-to-end docker-push test) can be substituted.
DOCKER_BUILDER ?= rumdl-builder

docker-builder:
	docker buildx inspect $(DOCKER_BUILDER) >/dev/null 2>&1 || \
		docker buildx create --name $(DOCKER_BUILDER) --driver docker-container

# Build the multi-arch image for every flavour (stays in the buildx cache;
# use docker-push to publish).
docker-build: docker-builder
	for flavor in $(DOCKER_FLAVORS); do \
		case $$flavor in \
			scratch) tags="-t $(DOCKER_IMAGE):$(VERSION) -t $(DOCKER_IMAGE):latest" ;; \
			*) tags="-t $(DOCKER_IMAGE):$(VERSION)-$$flavor -t $(DOCKER_IMAGE):$$flavor" ;; \
		esac && \
		echo "==> Building flavour $$flavor" && \
		docker buildx build \
			--builder $(DOCKER_BUILDER) \
			--platform $(DOCKER_PLATFORMS) \
			--build-arg VERSION=$(VERSION) \
			--build-arg REVISION=$(REVISION) \
			--build-arg ALPINE_VERSION=$(ALPINE_VERSION) \
			--target $$flavor-image \
			$$tags \
			-f Dockerfile $(DOCKER_CONTEXT) \
		|| exit 1; \
	done

# Build every flavour for every target platform and actually run each one:
# --version must work and a check on a known-clean file must exit 0. The
# non-native platform runs under QEMU emulation (see docker-binfmt), so a
# broken ENTRYPOINT, a non-static binary, or a wrong-arch COPY is caught for
# both architectures before anything is published. The scratch flavour has
# rumdl as ENTRYPOINT; the alpine flavour invokes it by name and must also
# start a shell, since a shell in the image is its reason to exist.
docker-verify:
	mkdir -p $(DOCKER_CONTEXT)/verify
	printf '# Sample\n\nA known-clean document.\n' > $(DOCKER_CONTEXT)/verify/sample.md
	for flavor in $(DOCKER_FLAVORS); do \
		case $$flavor in scratch) run="" ;; *) run="rumdl" ;; esac && \
		for platform in $$(echo "$(DOCKER_PLATFORMS)" | tr ',' ' '); do \
			echo "==> Verifying flavour $$flavor on $$platform" && \
			docker buildx build \
				--load \
				--platform "$$platform" \
				--build-arg VERSION=$(VERSION) \
				--build-arg REVISION=$(REVISION) \
				--build-arg ALPINE_VERSION=$(ALPINE_VERSION) \
				--target $$flavor-image \
				-t $(DOCKER_IMAGE):verify-$$flavor \
				-f Dockerfile $(DOCKER_CONTEXT) && \
			docker run --rm --platform "$$platform" $(DOCKER_IMAGE):verify-$$flavor $$run --version && \
			docker run --rm --platform "$$platform" \
				-v "$$(pwd)/$(DOCKER_CONTEXT)/verify:/data" \
				$(DOCKER_IMAGE):verify-$$flavor $$run check --no-cache --no-config sample.md \
			|| exit 1; \
			if [ "$$flavor" != "scratch" ]; then \
				docker run --rm --platform "$$platform" \
					$(DOCKER_IMAGE):verify-$$flavor /bin/sh -c 'rumdl --version' \
				|| exit 1; \
			fi; \
		done; \
	done

# Build and publish the multi-arch images for every flavour, with BuildKit
# SBOM and provenance attestations attached to the manifests, then assert
# the pushed manifests really contain every target platform.
#
# A published version tag is never re-pushed. Release binaries are not
# byte-reproducible, so a release workflow re-run over an existing version
# would move :VERSION to a new digest; a flavour whose version tag already
# exists is skipped, and only a definite "not found" counts as absent (any
# other lookup failure stops the push rather than guessing).
docker-push: docker-builder
	for flavor in $(DOCKER_FLAVORS); do \
		case $$flavor in \
			scratch) ref="$(DOCKER_IMAGE):$(VERSION)"; tags="-t $(DOCKER_IMAGE):$(VERSION) -t $(DOCKER_IMAGE):latest" ;; \
			*) ref="$(DOCKER_IMAGE):$(VERSION)-$$flavor"; tags="-t $(DOCKER_IMAGE):$(VERSION)-$$flavor -t $(DOCKER_IMAGE):$$flavor" ;; \
		esac && \
		if lookup=$$(docker buildx imagetools inspect "$$ref" 2>&1); then \
			echo "==> $$ref is already published; not re-pushing flavour $$flavor"; \
			continue; \
		elif [ "$$lookup" != "ERROR: $$ref: not found" ]; then \
			echo "error: could not tell whether $$ref exists:" >&2; \
			echo "$$lookup" >&2; \
			exit 1; \
		fi && \
		echo "==> Pushing flavour $$flavor" && \
		docker buildx build \
			--builder $(DOCKER_BUILDER) \
			--platform $(DOCKER_PLATFORMS) \
			--build-arg VERSION=$(VERSION) \
			--build-arg REVISION=$(REVISION) \
			--build-arg ALPINE_VERSION=$(ALPINE_VERSION) \
			--sbom=true \
			--provenance=mode=max \
			--target $$flavor-image \
			$$tags \
			--push \
			-f Dockerfile $(DOCKER_CONTEXT) \
		|| exit 1; \
	done
	for flavor in $(DOCKER_FLAVORS); do \
		case $$flavor in \
			scratch) tags="$(VERSION) latest" ;; \
			*) tags="$(VERSION)-$$flavor $$flavor" ;; \
		esac && \
		for tag in $$tags; do \
			for platform in $$(echo "$(DOCKER_PLATFORMS)" | tr ',' ' '); do \
				docker buildx imagetools inspect $(DOCKER_IMAGE):$$tag | grep -q "$$platform" \
					|| { echo "ERROR: $(DOCKER_IMAGE):$$tag is missing $$platform"; exit 1; }; \
			done; \
		done; \
	done

# Propose the current Oxc releases together so downstream libraries can
# share the same Oxc version, unless they need a newer Rust than the MSRV.
# The rolling PR runs the usual CI checks.
.PHONY: update-deps
update-deps:
	upd --apply --max-bump minor --min-age 7d --lock --no-color --format text Cargo.toml fuzz/Cargo.toml
	python3 scripts/update_oxc.py
	# The fuzz workspace resolves Oxc through its path dependency on rumdl.
	python3 scripts/update_fuzz_lock.py

# Reports of the updates the weekly refresh leaves for a human. upd --dry-run
# exits 1 when it found updates, which is what these reports exist to list,
# and 2 when a dependency could not be checked. Only the latter makes a report
# incomplete, so only the latter fails the target.
.PHONY: report-deps-major report-deps-tooling
report-deps-major:
	@status=0; \
	upd --dry-run --only-bump major --min-age 7d --no-color --format text Cargo.toml fuzz/Cargo.toml || status=$$?; \
	if [ $$status -gt 1 ]; then echo "Report incomplete: upd exited with status $$status."; exit $$status; fi

# The kinds cover workflow `uses:` refs, hooks, mise tools, and the mise
# version passed to each mise-action step; .github/workflows/dependencies.yml
# explains why both `actions` and `annotated` are needed.
report-deps-tooling:
	@status=0; \
	upd --dry-run --max-bump minor --min-age 7d --no-color --format text -l actions,pre-commit,mise,annotated || status=$$?; \
	if [ $$status -gt 1 ]; then echo "Report incomplete: upd exited with status $$status."; exit $$status; fi

test:
	$(HEAVY_TESTS) cargo nextest run --profile dev

test-quick:
	$(HEAVY_TESTS) cargo nextest run --profile quick

test-prek:
	$(HEAVY_TESTS) cargo nextest run --profile prek

test-smoke:
	$(HEAVY_TESTS) cargo nextest run --profile smoke

test-push:
	@echo "Running CI test suite (excludes performance tests)..."
	$(HEAVY_TESTS) sh -ec '\
		dir=$$(mktemp -d "$${TMPDIR:-/tmp}/rumdl-nextest.XXXXXX"); \
		trap "rm -rf \"$$dir\"" EXIT; \
		trap "exit 130" INT; \
		trap "exit 143" TERM; \
		cargo nextest archive --archive-file "$$dir/tests.tar.zst" --profile ci; \
		cargo nextest run --archive-file "$$dir/tests.tar.zst" --profile ci'

# CI partitions the same selection across runners. Local and release
# invocations without a partition run the entire selection.
CI_PARTITION_ARG = $(if $(CI_PARTITION),--partition $(CI_PARTITION))

.PHONY: test-ci
test-ci:
	$(HEAVY_TESTS) cargo nextest run --profile ci $(CI_PARTITION_ARG)

.PHONY: check-test-selection
check-test-selection:
	python3 scripts/test_check_test_selection.py
	python3 scripts/check-test-selection.py

# Run documentation tests. nextest cannot run doctests, so they are a separate
# gate; without this they compile-rot silently (the crate has runnable `///`
# examples with assertions).
test-doc:
	$(HEAVY_TESTS) cargo test --doc

.PHONY: test-ci-no-fail-fast
test-ci-no-fail-fast:
	$(HEAVY_TESTS) cargo nextest run --profile ci --no-fail-fast $(CI_PARTITION_ARG)

test-performance:
	@echo "Running performance tests (this may take a few minutes)..."
	@echo "Tests run serially to reduce noise - be patient!"
	$(HEAVY) cargo nextest run --profile performance

# The performance profile keeps wall-clock measurements exclusive.
test-complexity: export NEXTEST_TEST_THREADS ?= 2
test-complexity:
	@echo "Running O(n²) complexity regression tests..."
	@echo "These tests verify all rules maintain linear O(n) complexity."
	$(HEAVY) cargo nextest run --profile performance -E 'test(linear_complexity)'

# Build and run the criterion benches through CodSpeed. Inside the CodSpeed
# GitHub Action this produces instruction-count measurements; run locally it
# only checks that every bench builds and executes.
bench-codspeed: bench-codspeed-build bench-codspeed-run

bench-codspeed-build:
	cargo codspeed build --profile codspeed

bench-codspeed-run:
	cargo codspeed run

# Run idempotency property tests with elevated PROPTEST_CASES.
# This is on-demand because 2000 cases per rule is slow.
test-idempotency:
	@echo "Running idempotency property tests (2000 cases each, may take several minutes)..."
	PROPTEST_CASES=2000 $(HEAVY_TESTS) cargo nextest run \
		--test lib \
		--run-ignored all \
		-E 'test(/rules::(formatter_proptest|idempotency_pipeline|idempotency_corpus)::/)'

# Fuzz testing (requires nightly Rust)
#
# cargo-fuzz defaults --target to the triple cargo-fuzz ITSELF was built for,
# not the host being built on. CI installs a prebuilt musl-static cargo-fuzz,
# which made every run default to x86_64-unknown-linux-musl and die with
# "sanitizer is incompatible with statically linked libc" before fuzzing a
# single input. Pinning the target to this host's own triple keeps that
# explicit and works unchanged on macOS and Linux.
FUZZ_TARGET ?= $(shell rustc -vV | sed -n 's/^host: //p')

fuzz:
	@echo "Running fuzz test for fix idempotency (30 seconds)..."
	cargo +nightly fuzz run --target $(FUZZ_TARGET) fuzz_fix_idempotency -- -max_total_time=30

fuzz-long:
	@echo "Running extended fuzz test (5 minutes)..."
	cargo +nightly fuzz run --target $(FUZZ_TARGET) fuzz_fix_idempotency -- -max_total_time=300

# MD013 reflow must preserve what a document renders to (markdown-rs,
# pulldown-cmark, and comrak) and a second pass must change nothing. The oracle lives in
# fuzz/oracle/reflow_semantics.rs and is shared with `reflow-sweep`.
fuzz-reflow: fuzz-seed-corpus
	@echo "Fuzzing MD013 reflow semantics ($(FUZZ_TIME)s)..."
	cargo +nightly fuzz run --target $(FUZZ_TARGET) fuzz_reflow_semantics -- -max_total_time=$(FUZZ_TIME)

fuzz-sentence-layout: fuzz-seed-corpus
	cargo +nightly fuzz run --target $(FUZZ_TARGET) fuzz_sentence_layout -- -max_total_time=$(FUZZ_TIME)

# Checked-in synthetic fixtures are the baseline when the cached corpus is
# unavailable. Mutated inputs remain in the ignored, cached corpus directory.
fuzz-seed-corpus:
	@for seeds in fuzz/seeds/*; do \
		test -d "$$seeds" || continue; \
		target=$${seeds##*/}; \
		mkdir -p "fuzz/corpus/$$target" || exit 1; \
		cp "$$seeds"/* "fuzz/corpus/$$target/" || exit 1; \
	done

# Run the same oracle over real Markdown under every reflow mode. Violations go
# to REFLOW_SWEEP_OUT, one directory each with a `rumdl fmt` reproduction.
# REFLOW_SWEEP_BIN runs an existing rumdl binary instead of this checkout,
# which is how the oracle is shown to catch defects in an older build.
REFLOW_SWEEP_PATHS ?= docs:README.md:CHANGELOG.md:CONTRIBUTING.md
REFLOW_SWEEP_OUT ?= target/reflow-sweep
REFLOW_SWEEP_BIN ?=
reflow-sweep:
	RUMDL_REFLOW_SWEEP_PATHS="$(REFLOW_SWEEP_PATHS)" \
	RUMDL_REFLOW_SWEEP_OUT="$(abspath $(REFLOW_SWEEP_OUT))" \
	RUMDL_REFLOW_SWEEP_BIN="$(if $(REFLOW_SWEEP_BIN),$(abspath $(REFLOW_SWEEP_BIN)))" \
	$(HEAVY_TESTS) cargo nextest run --profile dev --run-ignored only -E 'test(reflow_sweep)' --no-capture

# Fuzz every target for a bounded time. Used by the scheduled fuzz workflow so
# the fix/lint/config/context paths get adversarial coverage on a cadence, not
# just fuzz_fix_idempotency on demand.
#
# FUZZ_SKIP permits explicit local exclusions. Scheduled runs cover every target.
FUZZ_TIME ?= 120
FUZZ_SKIP ?=
fuzz-all: fuzz-seed-corpus
	@echo "Fuzzing all targets ($(FUZZ_TIME)s each) for $(FUZZ_TARGET)..."
	@test -n "$(FUZZ_TARGET)" || { echo "FUZZ_TARGET is empty; could not detect host triple"; exit 1; }
	@targets=$$(cargo +nightly fuzz list) || exit 1; \
	failed=0; for t in $$targets; do \
		case " $(FUZZ_SKIP) " in *" $$t "*) echo "=== skipping $$t (FUZZ_SKIP) ==="; continue ;; esac; \
		echo "=== fuzzing $$t ==="; \
		cargo +nightly fuzz run --target $(FUZZ_TARGET) $$t -- -max_total_time=$(FUZZ_TIME) || failed=1; \
	done; exit $$failed

# The fuzz crate is compiled only by the weekly Fuzz workflow, so a library API
# change can leave a target uncompilable for weeks.
# A type check on stable (no sanitizer or nightly needed) turns that into a CI
# failure on the commit that caused it.
check-fuzz:
	cargo check --locked --manifest-path fuzz/Cargo.toml --bins

# Measure how closely rumdl and markdownlint agree over markdownlint's own test
# corpus (cloned and pinned by the script). Reports agreed / rumdl-only /
# markdownlint-only finding counts for the rules both tools implement, so parity
# is a tracked number rather than something noticed by hand. Pass MIN_AGREEMENT=N
# to fail below a floor, or ARGS='--json' for machine-readable output.
#
# markdownlint-cli2 is installed under target/parity rather than the repo root:
# the repo has no package.json, so a bare `npm install` walks up and installs
# into the parent directory (or $HOME). --prefix keeps it repo-local and
# throwaway. The rule list is read from the markdownlint that cli2 itself
# depends on, so the two always agree on which rules exist.
MIN_AGREEMENT ?=
PARITY_DIR := target/parity
PARITY_MARKDOWNLINT := $(PARITY_DIR)/node_modules/.bin/markdownlint-cli2
parity: build
	@mkdir -p $(PARITY_DIR)
	@test -x $(PARITY_MARKDOWNLINT) \
		|| npm install --no-save --no-audit --no-fund --prefix $(PARITY_DIR) markdownlint-cli2
	@python3 scripts/parity.py \
		--rumdl target/release/rumdl \
		--markdownlint $(PARITY_MARKDOWNLINT) \
		$(if $(MIN_AGREEMENT),--min-agreement $(MIN_AGREEMENT),) \
		$(ARGS)

# Audit dependencies for known vulnerabilities (RUSTSEC advisories). Reads
# Cargo.lock only; installs cargo-audit if missing.
audit:
	@command -v cargo-audit >/dev/null 2>&1 || cargo install cargo-audit --locked
	cargo audit

# Verify the crate still builds on its declared MSRV (Cargo.toml `rust-version`).
# Uses a clippy/check against the pinned toolchain so a feature stabilized after
# the MSRV floor is caught instead of silently passing CI on a newer toolchain.
msrv-check:
	@msrv=$$(awk -F '"' '/^rust-version/ {print $$2; exit}' Cargo.toml); \
	echo "Checking build on MSRV $$msrv..."; \
	rustup toolchain install "$$msrv" --profile minimal --no-self-update 2>/dev/null || true; \
	cargo "+$$msrv" check --all-features --workspace

# Smoke-test the WASI CLI build under wasmtime: build for wasm32-wasip1-threads
# and actually run it on a sample file. `build-wasi` only compiles; this
# exercises the WASI-specific fallbacks at runtime (process-id counter, real FS,
# stdio) so a regression in them is caught, not just a type error.
smoke-wasi: build-wasi
	@command -v wasmtime >/dev/null 2>&1 || { echo "wasmtime not found; install it to run the WASI smoke test"; exit 1; }
	@printf '# Title\n\nsome text   \n' > /tmp/rumdl-wasi-smoke.md
	@echo "Running the WASI CLI under wasmtime..."
	@out=$$(wasmtime run -W threads=y,shared-memory=y -S threads=y --dir /tmp \
		target/wasm32-wasip1-threads/debug/rumdl.wasm check --no-cache /tmp/rumdl-wasi-smoke.md 2>&1); \
	code=$$?; \
	echo "$$out"; \
	echo "$$out" | grep -q 'MD009' || { echo "WASI smoke FAILED: expected MD009 in output"; exit 1; }; \
	test $$code -eq 1 || { echo "WASI smoke FAILED: expected exit 1 (violation found), got $$code"; exit 1; }
	@echo "WASI smoke OK: the wasm CLI linted a file, found the trailing-space violation, and exited 1."
	@set -e; site=$$(mktemp -d); trap 'rm -rf "$$site"' EXIT; \
	printf '#  Title\n' > "$$site/original"; \
	cp "$$site/original" "$$site/page.md"; chmod 600 "$$site/page.md"; \
	wasi_rumdl() { wasmtime run -W threads=y,shared-memory=y -S threads=y --dir "$$site::/site" \
		target/wasm32-wasip1-threads/debug/rumdl.wasm "$$@" --isolated --no-cache; }; \
	printf '# Title\n' > "$$site/expected"; \
	wasi_rumdl fmt - < "$$site/page.md" > "$$site/formatted"; cmp "$$site/expected" "$$site/formatted"; \
	wasi_rumdl fmt --diff /site/page.md > "$$site/diff"; grep -Fxq '+# Title' "$$site/diff"; \
	assert_protected() { \
		code=0; wasi_rumdl "$$@" /site/page.md > "$$site/report" 2>&1 || code=$$?; \
		test $$code -eq 2 && grep -q 'cannot preserve file permissions' "$$site/report" || { cat "$$site/report"; exit 1; }; \
		cmp "$$site/original" "$$site/page.md"; \
		test -n "$$(find "$$site/page.md" -perm 0600 -print)"; \
	}; \
	assert_protected fmt; assert_protected check --fix; assert_protected fmt --preflight
	@site=$$(mktemp -d) && trap 'rm -rf "$$site"' EXIT && mkdir "$$site/docs" && \
	printf 'site_name: smoke\n' > "$$site/mkdocs.yml" && \
	printf '# Page\n\n- item\n\n    - nested\n' > "$$site/docs/index.md" && \
	cp "$$site/docs/index.md" "$$site/README.md" && \
	out=$$(wasmtime run -W threads=y,shared-memory=y -S threads=y --dir "$$site::/site" \
		target/wasm32-wasip1-threads/debug/rumdl.wasm check --no-cache /site/docs/index.md /site/README.md 2>&1); \
	code=$$?; \
	echo "$$out"; \
	echo "$$out" | grep -q 'README.md:5:1: \[MD007\]' || { echo "WASI smoke FAILED: expected MD007 in README.md, outside the docs directory"; exit 1; }; \
	! echo "$$out" | grep -q 'index.md' || { echo "WASI smoke FAILED: docs/index.md of an MkDocs site was not linted as mkdocs"; exit 1; }; \
	test $$code -eq 1 || { echo "WASI smoke FAILED: expected exit 1 (violation found), got $$code"; exit 1; }
	@echo "WASI smoke OK: the wasm CLI linted an MkDocs page with the mkdocs flavor."

clean:
	cargo clean

fmt:
	cargo fmt
	$(HEAVY) cargo clippy --fix --allow-dirty --allow-staged -- -D clippy::uninlined_format_args
	cargo fix --allow-dirty --allow-staged

# Verify Rust sources are rustfmt-clean (no changes applied). Run in CI so an
# unformatted contribution fails the gate instead of slipping in.
fmt-check:
	cargo fmt --check

# Pinned because a new zizmor release can add findings, and `make lint` then
# fails on main with no change in this repository. Bump it deliberately.
ZIZMOR_VERSION := 1.34.0

lint-actions:
	bash scripts/lint-actions.sh
	uvx zizmor@$(ZIZMOR_VERSION) --min-severity=medium .github/workflows/

lint-actions-all:
	bash scripts/lint-actions.sh
	uvx zizmor@$(ZIZMOR_VERSION) .github/workflows/

lint:
	$(HEAVY) cargo clippy --workspace --lib --bins --tests -- -D warnings -D clippy::uninlined_format_args
	$(MAKE) lint-actions

lint-all:
	$(HEAVY) cargo clippy --all-targets --all-features -- -D warnings -D clippy::uninlined_format_args
	$(MAKE) lint-actions

check:
	$(HEAVY) cargo check --all-targets --all-features

# Generate JSON schema for rumdl.toml
schema:
	cargo run --bin rumdl -- schema generate

# Check if JSON schema is up-to-date
check-schema:
	cargo run --bin rumdl -- schema check

# Sync the built-in code-block-tools table in docs/ from the registry.
sync-code-block-tools:
	cargo run --bin rumdl -- code-block-tools-docs generate

# Verify the built-in code-block-tools docs table is in sync with the registry.
check-code-block-tools:
	cargo run --bin rumdl -- code-block-tools-docs check

# Run the built-in code-block tools through rumdl against the real binaries. Each test
# skips when its tool is absent unless RUMDL_REQUIRE_CODE_BLOCK_TOOLS requires it.
# CI lists its provisioned tools; optional tools still skip.
test-code-block-tools:
	$(HEAVY_TESTS) cargo nextest run --locked --profile ci --test lib --no-tests fail -E 'test(code_block_tools_execution)'

# Verify version references in vership-tracked files are in sync with Cargo.toml.
# Guards against vership's text-mode version_files silently no-op'ing when the
# {prev} pattern drifts out of the file.
check-versions:
	python3 scripts/check-versions.py

# Sync rule-count sentinels in the README and docs/ from the rule registry.
sync-rule-docs:
	python3 scripts/check-rule-docs.py --write

# Verify rule-count claims in docs match the registry and docs/rules.md
# lists every rule. Guards against doc drift when rules are added/removed.
# Runs the guard's own regression suite first: the guard is the thing that
# prevents drift, so its logic must be verified wherever it runs.
check-rule-docs:
	python3 scripts/test_check_rule_docs.py
	python3 scripts/check-rule-docs.py

.PHONY: schemastore-source sync-schemastore-pr
schemastore-source:
	python3 scripts/schemastore_pr.py source

sync-schemastore-pr:
	bash scripts/sync-schemastore-pr.sh

.PHONY: test-exdoc-render
test-exdoc-render:
	python3 scripts/exdoc_render_check_test.py

# Hermetic tests for the release workflow's GitHub Release asset guard
# (scripts/release_assets.py), which otherwise executes only when a tag is
# released.
test-release-scripts:
	uv run --no-project python scripts/python_launcher_test.py
	uv run --no-project --with pyyaml==6.0.4 python scripts/windows_workflows_test.py
	python3 scripts/schemastore_pr_test.py
	python3 scripts/release_assets_test.py
	python3 scripts/check_versions_test.py
	python3 scripts/artifact_sizes_test.py
	python3 scripts/heavy_job_test.py

test-dependency-scripts:
	python3 scripts/deps_branch_test.py
	python3 scripts/update_oxc_test.py
	python3 scripts/update_fuzz_lock_test.py

doc:
	$(HEAVY) cargo doc --no-deps

# Deny every rustdoc warning in two builds: the published docs (default
# features, where a public item linking to a private one renders a dead link)
# and the contributor docs (all features and private items), so no doc link,
# public or internal, rots silently.
doc-check:
	RUSTDOCFLAGS="-D warnings" $(HEAVY) cargo doc --no-deps
	RUSTDOCFLAGS="-D warnings" $(HEAVY) cargo doc --no-deps --all-features --document-private-items

dev-install:
	maturin develop --release

# Benchmark targets
benchmark: benchmark-run benchmark-chart

.PHONY: benchmark-check benchmark-check-test
benchmark-check: benchmark-check-test
	@test -n "$(BASELINE)" || { echo "Set BASELINE to a previous rumdl binary" >&2; exit 2; }
	@$(HEAVY) python3 scripts/benchmark_check.py --baseline "$(BASELINE)" $(ARGS) $(CORPORA)

benchmark-check-test:
	@python3 scripts/benchmark_check_test.py

benchmark-run:
	@echo "Running cold start benchmarks..."
	@python3 scripts/benchmark_cold_start.py

benchmark-chart:
	@echo "Generating benchmark chart..."
	@uv run --with matplotlib python3 scripts/generate_benchmark_chart.py

.PHONY: setup-link-check resolve-lychee check-links-external test-link-check
setup-link-check:
	./scripts/mise-install.sh rust python cargo:cargo-binstall cargo:lychee

# Share one lookup across link checks without probing mise on every Make run.
# The shim refuses to read .mise.toml inside an untrusted Git snapshot,
# so resolve the real binary before running the checker there.
resolve-lychee:
ifneq ($(origin LYCHEE),command line)
	$(eval LYCHEE := $$(shell mise which lychee 2>/dev/null || command -v lychee 2>/dev/null || echo "mise exec -- lychee"))
endif

check-links: resolve-lychee
	python3 scripts/check_links.py push $(LYCHEE)

check-links-external: resolve-lychee
	python3 scripts/check_links.py external $(LYCHEE)

test-link-check:
	python3 scripts/test_check_links.py

# Documentation validation. The integration tests build as a single `lib`
# harness, so the module is selected by name filter rather than by --test.
# `make test` covers this too; this target runs it alone with output shown.
test-doc-completeness:
	$(HEAVY_TESTS) cargo test --test lib config::config_documentation_completeness -- --nocapture

# Assert the `docs/` tree is fmt-clean with the current rumdl code.
# Catches cases where someone hand-edits a docs file without running fmt,
# or where rumdl itself would want to rewrite a committed doc file.
# Uses the dev profile: the check takes a second with any binary, and the
# dev binary is the one a test run has just built.
docs-check:
	@echo "Checking docs/ is fmt-clean..."
	cargo run --quiet --bin rumdl -- fmt --check docs/

# Smoke-test the built documentation site (site/) for structural invariants
# that protect the homepage, linked assets, and primary conversion route. Runs
# after `zensical build` and before deploy.
# Build the playground into the generated site from this checkout: the browser
# wasm package (build-wasm) and the editor bundle compiled against its JS glue,
# which must come from the same build as the wasm. The playground therefore
# runs the same rumdl as the docs around it. Run after `zensical build`.
docs-playground: build-wasm playground-deps
	@test -d site || { echo "site/ not found; run 'zensical build' first"; exit 1; }
	cd web/playground && npm run build
	cp pkg/rumdl_lib_bg.wasm site/javascripts/rumdl_lib_bg.wasm

.PHONY: playground-deps test-playground
playground-deps:
	cd web/playground && npm ci

test-playground: playground-deps
	cd web/playground && ./node_modules/.bin/playwright-core install --only-shell --no-remove chromium && npm test

docs-smoke:
	@test -d site || { echo "site/ not found; run 'zensical build' first"; exit 1; }
	python3 scripts/docs_smoke_test.py site

# Remove generated pages, copied assets, and search entries sourced from files
# intentionally ignored by Git. This protects local and non-CI deployments
# without altering the ignored source material.
docs-sanitize:
	@test -d site || { echo "site/ not found; run 'zensical build' first"; exit 1; }
	python3 scripts/sanitize_docs_site.py site

docs-sanitize-test:
	python3 scripts/sanitize_docs_site_test.py

# Zensical's sitemap follows explicit navigation. Complete it with every
# generated public page after the publication boundary removes ignored output.
docs-sitemap:
	@test -d site || { echo "site/ not found; run 'zensical build' first"; exit 1; }
	python3 scripts/complete_docs_sitemap.py site

docs-sitemap-test:
	python3 scripts/complete_docs_sitemap_test.py

docs-benchmark-test:
	python3 scripts/benchmark_docs_test.py

# Assert every page in the nav ships its own meta description. Reads the built
# HTML rather than the frontmatter: an unquoted colon in a description makes
# the generator drop the key and serve the site-wide text, which leaves the
# source looking correct.
docs-descriptions:
	@test -d site || { echo "site/ not found; run 'zensical build' first"; exit 1; }
	python3 scripts/docs_descriptions_test.py site

# Verify canonical URLs, social metadata, structured data, public routes, and
# benchmark publication assets across the generated site.
docs-discoverability:
	@test -d site || { echo "site/ not found; run 'zensical build' first"; exit 1; }
	python3 scripts/docs_discoverability_test.py site

# Verify the privacy boundary and schema validation of the first-party adoption
# event endpoint without requiring a Cloudflare binding or network access.
docs-analytics:
	node scripts/docs_analytics_test.mjs

docs-search-test:
	node scripts/docs_search_test.mjs

# Build the documentation site and run every check on it, in deploy order: the
# checker self-tests, the Zensical build, the publication boundary and sitemap,
# the playground, then the checks that read the built site. The Documentation
# workflow runs exactly this, and so does the pre-push hook when documentation
# sources change. Steps run one at a time because each reads what the previous
# one wrote to site/.
docs-site:
	@command -v zensical >/dev/null || { echo "zensical not found; install the pinned version with 'mise install pipx:zensical'"; exit 1; }
	$(MAKE) docs-sanitize-test
	$(MAKE) docs-sitemap-test
	$(MAKE) docs-benchmark-test
	$(MAKE) docs-analytics
	$(MAKE) docs-search-test
	zensical build --clean
	$(MAKE) docs-sanitize
	$(MAKE) docs-sitemap
	$(MAKE) docs-playground test-playground
	$(MAKE) docs-smoke
	$(MAKE) docs-descriptions
	$(MAKE) docs-discoverability

release-patch:
	vership bump patch

release-minor:
	vership bump minor

release-major:
	vership bump major
