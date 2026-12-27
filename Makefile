# Clorraine project entry points.
#
# `make check` is the fast verification used during development: it validates
# the frozen specification suite on the host and runs the Rust tests in the
# pinned SDK container so every contributor uses the same toolchain.
#
# `make corpus-amiga` builds and runs the portable validation corpus on the
# hosted-amiga profile with the m68k GCC toolchain and the `vamos` emulator,
# diffing each program's output against its recorded output, and builds the
# FS-UAE-only programs (interrupt-counter and graphics) for the emulator leg.
#
# `make corpus-fs-uae` boots the FS-UAE-only programs in FS-UAE and diffs their
# captured output; it depends on `corpus-amiga` for the binaries and runs on the
# host, because FS-UAE needs the X display and the local SDK settings.
#
# `make run-fault-amiga` runs the runtime-fault programs under `vamos` on both
# hosted Amiga profiles and asserts the exact fault line, a nonzero exit, and
# that the run leaves no memory or library open behind.
#
# `make gate` runs the smallest set of these legs that covers a change; use it
# for task and phase gates.
#
# `make verify` is the full acceptance run: the fast check plus the
# host/hosted-amiga differential, every hosted-amiga cross-toolchain leg, and
# the runtime faults. It requires the SDK X display for the FS-UAE leg.
#
# `make asan` runs the memory-safety suites under AddressSanitizer.
# `make ubsan` runs the undefined-behavior suites under UBSan; it proves the
# leg is active with a known-overflow probe and is part of `make verify`.
# `make drop-helpers` runs the run suites, the fuzzer smoke matrix, the
# hosted-amiga corpus, and the Amiga runtime faults with every droppable value
# released through a generated drop helper; it is part of `make verify`.

DOCKER_MAKE ?= $(MAKE) -C docker
VERSION := $(shell sed -n 's/^version = "\([^"]*\)"/\1/p' compiler/Cargo.toml | head -1)

# Driver passthrough options.
#   PROFILE   host (default), hosted-amiga, hosted-amiga-13, or freestanding
#   EMULATOR  1 to boot the built program in FS-UAE on the host
#   CAPTURE   1 to write the program output to build/run/out.txt instead of streaming
PROFILE ?= host
EMULATOR ?= 0
CAPTURE ?= 0

# Driver flags derived from the options above.
PROFILE_ARG = $(if $(filter-out host,$(PROFILE)),--profile $(PROFILE),)
CAPTURE_ARG = $(if $(filter 1,$(CAPTURE)),--capture,)
# The artifact name the driver derives: the first source file's stem.
STEM = $(basename $(notdir $(FILE)))
# Prefix for the host FS-UAE wrapper when capturing.
CAPTURE_ENV = $(if $(filter 1,$(CAPTURE)),RUN_CAPTURE=1 ,)
# The A500 profile must boot the KS1.3 ROM through the ADF path; the assignments
# are expanded at make time so the shell sees real NAME=value words.
FS_UAE_ENV = $(if $(filter hosted-amiga-13,$(PROFILE)),AMIGA_MODEL=A500 KICKSTART=/amiga/roms/amiga-os-130.rom RUNNER=adf ,)

# Differential and sanitizer overrides reach the container through the
# environment, so a path with spaces stays one value and never becomes shell
# text. `make differential OUTDIR=...` and `make asan ASAN_SUITE_TIMEOUT=...`
# export these automatically.
export DIFF_ONLY
export OUTDIR
export ASAN_SUITE_TIMEOUT
export UBSAN_SUITE_TIMEOUT
export DROP_HELPERS_SUITE_TIMEOUT

.PHONY: gate gate-test check emission-diff emission-diff-test bench bench-fast bench-base bench-compare bench-flags bench-test bench-compile bench-shape asan ubsan drop-helpers fuzz fuzz-test fuzz-smoke fuzz-smoke-host fuzz-model fuzz-model-smoke differential corpus-amiga corpus-fs-uae run-fault-amiga verify run build toolchain-check fs-uae-check dist dist-verify dist-check acceptance acceptance-check setup setup-check vscode-check vscode-package site-dev site-check sdk-registry sdk-issues sdk-a500-smoke sdk-a500-boing sdk-a500-sprites sdk-a500-paddle sdk-a500-text sdk-a500-assets sdk-a500-gui sdk-a500-exec sdk-a500-fault-cleanup sdk-advanced-build sdk-a600-services sdk-a1200-workbench sdk-bundle9-build sdk-a500-diskfont sdk-a600-addons sdk-a600-ks31-addons sdk-a1200-ks30-addons sdk-a1200-addons sdk-rtg-build sdk-a1200-rtg sdk-a4000-rtg-piv demo demo-check channel-assets demo-youtube

# The short tool suites come first: a mistake in one shows within minutes, not
# after the workspace tests.
check:
	./spec/check.sh
	tools/amiga-sdk/registry_test.sh
	$(MAKE) gate-test
	$(MAKE) emission-diff-test
	$(MAKE) bench-test
	$(MAKE) fuzz-test
	$(MAKE) setup-check
	$(MAKE) dist-check
	$(DOCKER_MAKE) exec CMD="cargo test --workspace"
	$(DOCKER_MAKE) exec CMD="cargo check --workspace --target x86_64-pc-windows-gnu"
	$(MAKE) fuzz-smoke
	$(MAKE) fuzz-model-smoke

# The smallest gate that covers a change: `tools/gate/gate.py` maps the paths
# changed since BASE (default HEAD, the uncommitted work) to the legs that
# observe them and runs only those, printing why each was chosen. `DRY=1`
# prints the selection only. A plan passes its phase baseline as BASE.
gate:
	python3 tools/gate/gate.py $(if $(BASE),--base $(BASE),) $(if $(filter 1,$(DRY)),--dry-run,)

gate-test:
	python3 -m unittest discover -s tools/gate/tests -t tools/gate -v

# Base/head emission diff: build clc at BASE (a commit) in a scratch worktree
# and the head clc, then compare the emitted C, exit status and stderr of both
# for every spec, example, benchmark, fuzzer-seed and typed-C fixture program
# on every profile. ARGS passes extra arguments to the tool, for example
# ARGS='--ignore-line-directives'.
emission-diff:
	@test -n "$(BASE)" || { echo 'usage: make emission-diff BASE=<commit>'; exit 2; }
	@mkdir -p "$(CURDIR)/build/tmp"
	TMPDIR="$(CURDIR)/build/tmp" $(DOCKER_MAKE) exec CMD="cargo build --bin clc --quiet && python3 tools/emission/emission_diff.py run --base $(BASE)$(if $(ARGS), $(ARGS),)"

emission-diff-test:
	$(DOCKER_MAKE) exec CMD="python3 -m unittest discover -s tools/emission/tests -t tools/emission -v"

# Build the portable programs with a user-supplied upstream Amiga toolchain.
# This is a local product check; it does not install, configure, or run an
# emulator. TOOLCHAIN is the extracted root containing bin/m68k-amigaos-gcc.
toolchain-check:
	@test -n "$(TOOLCHAIN)" || { echo 'usage: make toolchain-check TOOLCHAIN=PATH'; exit 2; }
	@mkdir -p "$(CURDIR)/build/tmp"
	TMPDIR="$(CURDIR)/build/tmp" CODEOPS_TMPDIR="$(CURDIR)/build/tmp" $(DOCKER_MAKE) exec CMD="cargo build --workspace"
	TMPDIR="$(CURDIR)/build/tmp" CODEOPS_TMPDIR="$(CURDIR)/build/tmp" bash tools/setup/toolchain_check.sh "$(TOOLCHAIN)"

# Build a local candidate: the Linux archive, the Windows zip, both
# installers, and checksums. Docker is the maintainer build dependency; the
# output stays in build/dist and nothing is tagged, published, or uploaded.
# The VS Code extension is published to the Marketplace by its own workflow,
# whose version check needs tools/vscode/package.json to match this version.
dist:
	@test "$(VERSION)" = "$$(sed -n 's/^[[:space:]]*"version": "\([^"]*\)".*/\1/p' tools/vscode/package.json | head -1)" || { echo "dist: VERSION $(VERSION) does not match tools/vscode/package.json"; exit 1; }
	$(DOCKER_MAKE) exec CMD="cargo build --release --workspace"
	# Assets from an earlier candidate (an older version, or a VSIX from before
	# the Marketplace) would fail verification; start from a clean set.
	rm -f build/dist/*.tar.gz build/dist/*.zip build/dist/*.vsix build/dist/install.sh build/dist/install.ps1 build/dist/SHA256SUMS
	rm -rf build/dist/stage
	mkdir -p "build/dist/stage/clorraine-$(VERSION)-x86_64-linux/bin"
	cp target/release/clc target/release/clorraine target/release/clorraine-lsp \
		"build/dist/stage/clorraine-$(VERSION)-x86_64-linux/bin/"
	cp LICENSE LICENSE-EXCEPTION.md NOTICE THIRD_PARTY_NOTICES.md \
		"build/dist/stage/clorraine-$(VERSION)-x86_64-linux/"
	printf '# Clorraine %s\n' "$(VERSION)" >"build/dist/stage/clorraine-$(VERSION)-x86_64-linux/README.md"
	$(DOCKER_MAKE) exec CMD="cargo build --release --workspace --target x86_64-pc-windows-gnu"
	rm -rf build/dist/wstage
	mkdir -p "build/dist/wstage/clorraine-$(VERSION)-x86_64-windows/bin"
	cp target/x86_64-pc-windows-gnu/release/clc.exe target/x86_64-pc-windows-gnu/release/clorraine.exe \
		target/x86_64-pc-windows-gnu/release/clorraine-lsp.exe \
		"build/dist/wstage/clorraine-$(VERSION)-x86_64-windows/bin/"
	cp LICENSE LICENSE-EXCEPTION.md NOTICE THIRD_PARTY_NOTICES.md \
		"build/dist/wstage/clorraine-$(VERSION)-x86_64-windows/"
	printf '# Clorraine %s\n' "$(VERSION)" >"build/dist/wstage/clorraine-$(VERSION)-x86_64-windows/README.md"
	bash tools/setup/package.sh --stage "build/dist/stage/clorraine-$(VERSION)-x86_64-linux" \
		--windows-stage "build/dist/wstage/clorraine-$(VERSION)-x86_64-windows" \
		--output build/dist --version "$(VERSION)"

# Check the pins, versions, layout, and checksums of an existing candidate.
dist-verify:
	bash tools/setup/package.sh --verify --output build/dist --version "$(VERSION)"

# Hermetic installer and producer tests; no Docker, network, toolchain, or ROM.
dist-check:
	bash tools/setup/tests/install.spec.test.sh
	bash tools/setup/tests/install.impl.test.sh
	bash tools/setup/tests/dist.spec.test.sh
	bash tools/setup/tests/windows-dist.spec.test.sh
	bash tools/setup/tests/windows-dist.impl.test.sh
	cd tools/setup && PYTHONPATH=tests python3 -m unittest acceptance_spec acceptance_windows_spec acceptance_windows_impl test_retained_inputs -v

# Run the full local acceptance from an exact candidate and pinned inputs.
# PUBLISH_RUN and PUBLISH_SHA256 name the run that published the extension;
# EDITOR_CONFIRMED=1 records the in-person VS Code check.
ACCEPTANCE_USAGE = usage: make acceptance CANDIDATE=DIR TOOLCHAIN_ARCHIVE=PATH KICKSTART=PATH KICKSTART13=PATH PUBLISH_RUN=ID PUBLISH_SHA256=HEX [EDITOR_CONFIRMED=1]
acceptance:
	@test -n "$(CANDIDATE)" || { echo '$(ACCEPTANCE_USAGE)'; exit 2; }
	@test -n "$(TOOLCHAIN_ARCHIVE)" || { echo '$(ACCEPTANCE_USAGE)'; exit 2; }
	@test -n "$(KICKSTART)" || { echo '$(ACCEPTANCE_USAGE)'; exit 2; }
	@test -n "$(KICKSTART13)" || { echo '$(ACCEPTANCE_USAGE)'; exit 2; }
	@test -n "$(PUBLISH_RUN)" -a -n "$(PUBLISH_SHA256)" || { echo '$(ACCEPTANCE_USAGE)'; exit 2; }
	PUBLISH_RUN="$(PUBLISH_RUN)" PUBLISH_SHA256="$(PUBLISH_SHA256)" EDITOR_CONFIRMED="$(EDITOR_CONFIRMED)" \
		bash tools/setup/acceptance.sh "$(CANDIDATE)" "$(TOOLCHAIN_ARCHIVE)" "$(KICKSTART)" "$(KICKSTART13)"

# Validate one recorded acceptance record against the exact local candidate.
acceptance-check:
	@test -n "$(EVIDENCE)" || { echo 'usage: make acceptance-check EVIDENCE=PATH CANDIDATE=DIR'; exit 2; }
	@test -n "$(CANDIDATE)" || { echo 'usage: make acceptance-check EVIDENCE=PATH CANDIDATE=DIR'; exit 2; }
	python3 tools/setup/acceptance.py --evidence "$(EVIDENCE)" --candidate "$(CANDIDATE)"

# Run the verified FS-UAE guest path with a licensed KS3.1 A1200 ROM.
# TOOLCHAIN is optional when the CLI already has a stored selection.
fs-uae-check:
	@test -n "$(KICKSTART)" || { echo 'usage: make fs-uae-check KICKSTART=PATH [TOOLCHAIN=PATH]'; exit 2; }
	@mkdir -p "$(CURDIR)/build/tmp"
	TMPDIR="$(CURDIR)/build/tmp" CODEOPS_TMPDIR="$(CURDIR)/build/tmp" $(DOCKER_MAKE) exec CMD="cargo build --workspace"
	TMPDIR="$(CURDIR)/build/tmp" CODEOPS_TMPDIR="$(CURDIR)/build/tmp" bash tools/setup/fs_uae_check.sh "$(KICKSTART)" "$(TOOLCHAIN)"

# Detect and optionally prepare the Amiga SDK. `FETCH=1` builds the pinned
# image from public upstream sources; `DRY=1` reports the plan without running
# it; `YES=1` skips confirmation. Licensed ROMs and Workbench media are never
# downloaded or copied.
setup:
	python3 tools/setup/install_sdk.py $(if $(filter 1,$(FETCH)),--fetch,) $(if $(filter 1,$(DRY)),--dry-run,) $(if $(filter 1,$(YES)),--yes,)

# The Docker SDK installer tests only. Installer/producer/acceptance/removal
# suites run under `make dist-check`; `setup-check` must not pin the new
# tools/setup/install.sh.
setup-check:
	cd tools/setup && python3 -m unittest discover -s tests -t tests -p 'test_[cdf]*.py' -v

# Type-check, test, package, and audit the VS Code extension. The language
# server is built in the pinned container; Node.js 22+ must be on the host PATH
# (the same requirement as `make demo-check`).
vscode-check:
	@command -v node >/dev/null || { echo "vscode-check: Node.js 22+ is required on PATH"; exit 2; }
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet"
	@test -d tools/vscode/node_modules || (cd tools/vscode && npm ci --silent)
	cd tools/vscode && npm run typecheck
	cd tools/vscode && npm run build
	cd tools/vscode && npm run stage
	cd tools/vscode && npm test
	cd build/vscode/extension && ../../../tools/vscode/node_modules/.bin/vsce package --out ../clorraine-$(VERSION).vsix
	python3 tools/vscode/scripts/audit_vsix.py --vsix build/vscode/clorraine-$(VERSION).vsix --extract build/vscode/extracted
	CLORRAINE_VSIX=$(CURDIR)/build/vscode/clorraine-$(VERSION).vsix CLORRAINE_LSP=$(CURDIR)/target/debug/clorraine-lsp node --test tools/vscode/test/packaged.test.ts

vscode-package:
	@command -v node >/dev/null || { echo "vscode-package: Node.js 22+ is required on PATH"; exit 2; }
	@test -d tools/vscode/node_modules || (cd tools/vscode && npm ci --silent)
	cd tools/vscode && npm run build && npm run stage
	cd build/vscode/extension && ../../../tools/vscode/node_modules/.bin/vsce package --out ../clorraine-$(VERSION).vsix
	@echo "vscode-package: build/vscode/clorraine-$(VERSION).vsix"

# Benchmark harness (generated C: emitted size, section size, host time, m68k
# instruction count). `bench` traces; `bench-fast` skips the trace for
# iteration; `bench-base` builds the recorded base compiler; `bench-compare`
# enforces the comparison invariants and any declared `REQUIRE` expectations.
bench:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/perf/bench.py run --compiler-git $$(git rev-parse HEAD) --label head --out build/perf/head.json"

bench-fast:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/perf/bench.py run --compiler-git $$(git rev-parse HEAD) --label head-fast --out build/perf/head-fast.json --no-trace"

bench-base:
	@test -n "$(COMMIT)" || { echo 'usage: make bench-base COMMIT=<ref>'; exit 2; }
	@sha=$$(git rev-parse --verify --quiet "$(COMMIT)^{commit}") || { echo "bench-base: unknown commit: $(COMMIT)"; exit 2; }; \
	BASE_COMMIT=$$sha $(DOCKER_MAKE) exec PASSTHROUGH="BASE_COMMIT" CMD="docker/scripts/bench-base.sh"

bench-compare:
	$(DOCKER_MAKE) exec CMD="python3 tools/perf/bench.py compare $(addprefix --require ,$(REQUIRE)) build/perf/base.json build/perf/head.json"

bench-flags:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/perf/flag_audit.py run --check --out build/perf/flags.json"

bench-test:
	$(DOCKER_MAKE) exec CMD="python3 -m unittest discover -s tools/perf/tests -t tools/perf -v"

# Compiler-throughput baseline: wall time and peak RSS for the release clc on
# the spec corpus, benchmarks, large examples, and generated inputs. The
# harness also compares two result documents (`compile_time.py compare`).
bench-compile:
	$(DOCKER_MAKE) exec CMD="cargo build --release --bin clc --quiet && python3 tools/perf/compile_time.py run --clc target/release/clc --label compile-head --out build/perf/compile-head.json"

# Deterministic differential fuzzer. `fuzz-test` runs the harness unit tests;
# `fuzz-smoke` is the bounded default-gate matrix; `fuzz-smoke-host` is its
# host-only fallback; `fuzz` is the longer local run.
fuzz-test:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 -m unittest discover -s tools/fuzz/tests -t tools/fuzz -v"

fuzz-smoke:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/fuzz/fuzz.py run --mode smoke"

fuzz-smoke-host:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/fuzz/fuzz.py run --mode smoke-host"

# Programs whose output a model of the language predicts, so a wrong value is
# seen without a second compiler. FUZZ_MODEL_ARGS is added to the defaults, so
# `--seed-start 8000` runs as many functions from another seed.
FUZZ_MODEL_ARGS ?=
fuzz-model:
	$(DOCKER_MAKE) exec CMD="cargo build --release -p clc --bin clc --quiet && python3 tools/fuzz/fuzz.py model --clc target/release/clc --packs 200 --target-packs 4 $(FUZZ_MODEL_ARGS)"

# The bounded run of `make check`: 2,000 functions of every family, 80 of them also on m68k,
# with the debug compiler, whose verifier runs. A stop on a nested effect
# (issues #374 and #416) is allowed until it is fixed.
fuzz-model-smoke:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/fuzz/fuzz.py model --packs 50 --target-packs 2 --stops nested-effect"

fuzz:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && python3 tools/fuzz/fuzz.py run --mode full"

bench-shape:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && docker/scripts/bench-shape.sh"

# Run every suite that references RDC_ASAN under AddressSanitizer. The runner
# installs a temporary `cc` wrapper that links ASan children with `-no-pie`,
# because the SDK image's GCC 12 ASan runtime is unstable for PIE executables.
# Each suite runs serially in its own bounded process.
asan:
	$(DOCKER_MAKE) exec PASSTHROUGH="ASAN_SUITE_TIMEOUT" CMD="docker/scripts/asan-suite.sh"

# Run every suite that references RDC_UBSAN under UndefinedBehaviorSanitizer.
# The runner proves the leg is active with a known-overflow probe, then runs
# each suite serially in its own bounded process with -no-pie sanitizer links.
ubsan:
	$(DOCKER_MAKE) exec PASSTHROUGH="UBSAN_SUITE_TIMEOUT" CMD="docker/scripts/ubsan-suite.sh"

# Run the emitted drops through their generated helpers everywhere:
# `CLORRAINE_FORCE_DROP_HELPERS=1` gives every droppable struct and fixed array
# a helper. The host run suites build under AddressSanitizer through a `cc`
# wrapper and run unchanged, the fuzzer smoke matrix runs with the switch, and
# the hosted-amiga corpus and the runtime faults on both Amiga profiles run
# with it too.
drop-helpers:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet"
	$(DOCKER_MAKE) exec PASSTHROUGH="DROP_HELPERS_SUITE_TIMEOUT" CMD="docker/scripts/drop-helpers.sh"
	CLORRAINE_FORCE_DROP_HELPERS=1 $(DOCKER_MAKE) exec PASSTHROUGH="CLORRAINE_FORCE_DROP_HELPERS" CMD="docker/scripts/corpus-amiga.sh"
	CLORRAINE_FORCE_DROP_HELPERS=1 $(DOCKER_MAKE) exec PASSTHROUGH="CLORRAINE_FORCE_DROP_HELPERS" CMD="docker/scripts/run-fault-amiga.sh"
	@echo "drop-helpers: all legs passed"

# Compare host and hosted-amiga stdout for three portable programs. This is a
# convenience gate over the same outputs the corpus pins, not an independent
# signal. `DIFF_ONLY=1` re-diffs an existing OUTDIR without rebuilding, which
# is the negative-control path.
differential:
	$(DOCKER_MAKE) exec PASSTHROUGH="DIFF_ONLY OUTDIR" CMD="docker/scripts/differential-seed.sh"

# Developer convenience: build the driver, then run one program.
#   make run FILE=hello.clo                                  host, streamed
#   make run FILE=hello.clo PROFILE=hosted-amiga             Amiga, under vamos
#   make run FILE=hello.clo PROFILE=hosted-amiga-13          A500/1.3, under vamos
#   make run FILE=hello.clo PROFILE=hosted-amiga EMULATOR=1   Amiga, boot FS-UAE
#   make run FILE=hello.clo PROFILE=hosted-amiga EMULATOR=1 CAPTURE=1  Amiga, capture FS-UAE output
#
# FS-UAE runs on the host (the SDK container cannot launch it), so EMULATOR=1
# builds the program in the container and then boots the emulator here.
#
# `FILE` is trusted developer input, never a forwarded untrusted value: it is
# interpolated into the container command, so only pass a path you typed
# yourself. (The driver itself spawns the compiler without a shell; this
# passthrough is the one place where the value reaches one.)
ifeq ($(EMULATOR),1)
run:
	@test -n "$(FILE)" || { echo 'usage: make run FILE=<source.clo> [PROFILE=hosted-amiga|hosted-amiga-13] [EMULATOR=1] [CAPTURE=1]'; exit 2; }
	@case "$(PROFILE)" in hosted-amiga|hosted-amiga-13) ;; *) echo 'EMULATOR=1 requires PROFILE=hosted-amiga or hosted-amiga-13'; exit 2;; esac
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile $(PROFILE) $(FILE)"
	$(FS_UAE_ENV)$(CAPTURE_ENV)$(DOCKER_MAKE) run PROG=build/clorraine/$(STEM)/$(PROFILE)/$(STEM)
else
run:
	@test -n "$(FILE)" || { echo 'usage: make run FILE=<source.clo> [PROFILE=hosted-amiga|hosted-amiga-13] [CAPTURE=1]'; exit 2; }
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine run $(PROFILE_ARG) $(CAPTURE_ARG) $(FILE)"
endif

# Like `run`, but only builds the program (no execution).
build:
	@test -n "$(FILE)" || { echo 'usage: make build FILE=<source.clo> [PROFILE=hosted-amiga]'; exit 2; }
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build $(PROFILE_ARG) $(FILE)"

corpus-amiga:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet"
	$(DOCKER_MAKE) exec CMD="docker/scripts/corpus-amiga.sh"

corpus-fs-uae: corpus-amiga
	docker/scripts/corpus-fs-uae.sh

run-fault-amiga:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet"
	$(DOCKER_MAKE) exec CMD="docker/scripts/run-fault-amiga.sh"

verify:
	$(MAKE) check
	$(MAKE) bench-shape
	$(MAKE) ubsan
	$(MAKE) drop-helpers
	$(MAKE) sdk-a500-smoke
	$(MAKE) sdk-a500-boing
	$(MAKE) sdk-a500-sprites
	$(MAKE) sdk-a500-paddle
	$(MAKE) sdk-a500-text
	$(MAKE) sdk-a500-assets
	$(MAKE) sdk-a500-gui
	$(MAKE) sdk-a500-exec
	$(MAKE) sdk-a500-fault-cleanup
	$(MAKE) sdk-a600-services
	$(MAKE) sdk-a1200-workbench
	$(MAKE) sdk-a500-diskfont
	$(MAKE) sdk-a600-addons
	$(MAKE) sdk-a600-ks31-addons
	$(MAKE) sdk-a1200-ks30-addons
	$(MAKE) sdk-a1200-addons
	$(MAKE) sdk-a1200-rtg
	$(MAKE) sdk-a4000-rtg-piv
	$(MAKE) DIFF_ONLY=0 differential
	$(MAKE) corpus-fs-uae
	$(MAKE) run-fault-amiga
	@echo "verify: all legs passed"

# Amiga SDK registry: validate the capability map and regenerate the coverage
# view. The registry is the source of truth; the generated view is committed.
sdk-registry:
	tools/amiga-sdk/registry.sh check
	tools/amiga-sdk/registry.sh coverage > docs/amiga-sdk/coverage.md
	@echo "sdk-registry: coverage written"

# Generate one tracking-issue body per bundle under build/amiga-sdk/issues/.
sdk-issues:
	tools/amiga-sdk/registry.sh issues
	@echo "sdk-issues: bodies in build/amiga-sdk/issues"

# A500/Kickstart 1.3 runtime smoke: build the hello program under the 1.3
# profile, decrypt the licensed Kickstart 1.3 ROM locally, boot a clean ADF in
# FS-UAE as an A500, and compare the captured screen line to the golden image.
sdk-a500-smoke:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile hosted-amiga-13 examples/hello/hello.clo"
	docker/scripts/a500-smoke.sh build/clorraine/hello/hosted-amiga-13/hello

# A500/Kickstart 1.3 native-video smoke: build Boing under the 1.3 profile,
# boot it on the real Kickstart 1.3 ROM, see the live custom display, and match
# the final frame checksum line to the committed golden crop.
sdk-a500-boing:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile hosted-amiga-13 examples/amiga/boing.clo"
	docker/scripts/a500-boing-smoke.sh build/clorraine/boing/hosted-amiga-13/boing

# A500/Kickstart 1.3 sprite smoke: build the sprite demo under the 1.3 profile,
# boot it on the real Kickstart 1.3 ROM, compare the held sprite screen, and
# match the hardware-collision line.
sdk-a500-sprites:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile hosted-amiga-13 examples/amiga/sprite-demo.clo"
	docker/scripts/a500-sprite-smoke.sh build/clorraine/sprite-demo/hosted-amiga-13/sprite-demo

# A500/Kickstart 1.3 paddle game smoke: build the audio/input/timer demo under
# the 1.3 profile, boot it on the real Kickstart 1.3 ROM, compare the held court,
# and match the hit/audio/input line.
sdk-a500-paddle:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile hosted-amiga-13 examples/amiga/paddle.clo"
	docker/scripts/a500-paddle-smoke.sh build/clorraine/paddle/hosted-amiga-13/paddle

# A500/Kickstart 1.3 text/layers smoke: build the scrolling demo under the 1.3
# profile, boot it on the real Kickstart 1.3 ROM, compare the held layer frame,
# and match the measured text line.
sdk-a500-text:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile hosted-amiga-13 examples/amiga/scroller.clo"
	docker/scripts/a500-text-smoke.sh build/clorraine/scroller/hosted-amiga-13/scroller

# A500/Kickstart 1.3 DOS/asset smoke: build the ILBM viewer in release mode,
# boot it on the real Kickstart 1.3 ROM, compare the held image frame, and match
# the report line. Release keeps the executable small enough for the ADF and
# chip-RAM budget.
sdk-a500-assets:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --release --profile hosted-amiga-13 examples/amiga/imageviewer.clo"
	docker/scripts/a500-assets-smoke.sh build/clorraine/imageviewer/hosted-amiga-13/imageviewer

sdk-a500-gui:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --release --profile hosted-amiga-13 examples/amiga/gui.clo"
	docker/scripts/a500-gui-smoke.sh build/clorraine/gui/hosted-amiga-13/gui

sdk-a500-exec:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --release --profile hosted-amiga-13 examples/amiga/exec-demo.clo"
	docker/scripts/a500-exec-smoke.sh build/clorraine/exec-demo/hosted-amiga-13/exec-demo

# A500/KS1.3 fault-cleanup gate: boots the licensed Workbench 1.3.5 HDF, runs
# the fault-cleanup and protocol probes between walker snapshots, and asserts
# that every probe leaves the system state unchanged, including the Shell's
# current directory. The screen-text crash-safety probe's clipped text is
# compared in the native capture; the last case reads a disk block into memory
# outside chip RAM.
sdk-a500-fault-cleanup:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet"
	docker/scripts/a500-fault-cleanup-smoke.sh

# Advanced 2.0+ build: the Workbench and services demos plus the two test-only
# Workbench fixtures, the test-only interrupt-chain fixture, the resize-probe
# driver, and a nix20 build of the test-only system-state walker (the A1200
# add-ons gate runs it around dt-order). The demos are
# compiled once with the debug warning line (a developer copy is kept under
# build/amiga-sdk) and then rebuilt with the
# shipped release flags, which the A600/A1200 gates run. The gates boot
# A600/KS2.05 and A1200/KS3.1 directory hard drives; the A1200 gate also
# compares the native Workbench capture.
sdk-advanced-build:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --profile hosted-amiga examples/amiga/services.clo && ./target/debug/clorraine build --profile hosted-amiga examples/amiga/workbench.clo"
	$(DOCKER_MAKE) exec CMD="mkdir -p build/amiga-sdk && cp build/clorraine/workbench/hosted-amiga/workbench build/amiga-sdk/workbench-debug && cp build/clorraine/services/hosted-amiga/services build/amiga-sdk/services-debug"
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --release --profile hosted-amiga examples/amiga/services.clo && ./target/debug/clorraine build --release --profile hosted-amiga examples/amiga/workbench.clo"
	$(DOCKER_MAKE) exec CMD="m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -fwrapv -O0 -Wall -Wextra -Werror -o build/amiga-sdk/workbench-start docker/scripts/workbench-start.c -lamiga -lm"
	$(DOCKER_MAKE) exec CMD="m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -fwrapv -O0 -Wall -Wextra -Werror -o build/amiga-sdk/workbench-post docker/scripts/workbench-post.c -lamiga -lm"
	$(DOCKER_MAKE) exec CMD="m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -fwrapv -O0 -Wall -Wextra -Werror -o build/amiga-sdk/irq-chain docker/scripts/irq-chain.c -lamiga -lm"
	$(DOCKER_MAKE) exec CMD="m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -O2 -Wall -Wextra -Werror -s -o build/amiga-sdk/walker docker/scripts/fault-cleanup-walker.c"
	$(DOCKER_MAKE) exec CMD="m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -fwrapv -O0 -Wall -Wextra -Werror -o build/amiga-sdk/wb-resize-driver docker/scripts/wb-resize-driver.c -lamiga -lm && ./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/protocol/wb-resize.clo"

sdk-a600-services: sdk-advanced-build
	docker/scripts/a600-services-smoke.sh build/clorraine/workbench/hosted-amiga/workbench build/clorraine/services/hosted-amiga/services

sdk-a1200-workbench: sdk-advanced-build
	docker/scripts/a1200-workbench-smoke.sh build/clorraine/workbench/hosted-amiga/workbench build/clorraine/services/hosted-amiga/services

# Bundle 9 closeout demos and gates. The demos are release builds because the
# A600/A1200 gates boot 1 MB / 2 MB machines and the debug images do not fit.
sdk-bundle9-build:
	$(DOCKER_MAKE) exec CMD="docker/scripts/build-bundle9-demos.sh"

sdk-a500-diskfont:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --release --profile hosted-amiga-13 examples/amiga/diskfont.clo"
	docker/scripts/a500-diskfont-smoke.sh build/clorraine/diskfont/hosted-amiga-13/diskfont

# The A600 gate also checks that the GadTools text and string gadgets draw no
# label to their left, and runs the IFF clipboard probe, the probe that raw
# clips are refused, and the text-clip probe on the 2.04 clipboard.device.
sdk-a600-addons: sdk-bundle9-build
	$(DOCKER_MAKE) exec CMD="./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/crash-safety/clip-iff.clo && ./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/protocol/clip-reject.clo && ./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/protocol/clip-text.clo"
	docker/scripts/a600-addons-smoke.sh

# The A600/KS3.1 gate also runs the nonvolatile padding probe.
sdk-a600-ks31-addons: sdk-bundle9-build
	$(DOCKER_MAKE) exec CMD="./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/protocol/nv-pad.clo"
	docker/scripts/a600-ks31-addons-smoke.sh

sdk-a1200-ks30-addons: sdk-bundle9-build
	$(DOCKER_MAKE) exec CMD="mkdir -p build/amiga-sdk && m68k-amigaos-gcc -std=c99 -mcrt=nix20 -m68000 -fwrapv -O0 -Wall -Wextra -Werror -o build/amiga-sdk/colorwheel-probe docker/scripts/colorwheel-probe.c -lamiga -lm"
	docker/scripts/a1200-ks30-addons-smoke.sh

# The A1200 gate also runs the crash-safety probes after its legs: each one
# calls a stdlib entry on a path that used to crash or hang the machine.
CRASH_SAFETY_A1200 := pubscreen-wb region-free guide-late clip-raw clip-iff text-offscreen
# It also runs the protocol probes; irq-probe runs under the interrupt-chain
# fixture that sdk-advanced-build compiles.
PROTOCOL_A1200 := card-twice clip-reject clip-text dt-order irq-probe

sdk-a1200-addons: sdk-bundle9-build sdk-advanced-build
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet$(foreach probe,$(CRASH_SAFETY_A1200), && ./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/crash-safety/$(probe).clo)$(foreach probe,$(PROTOCOL_A1200), && ./target/debug/clorraine build --release --profile hosted-amiga examples/robustness/protocol/$(probe).clo)"
	docker/scripts/a1200-addons-smoke.sh

sdk-rtg-build:
	$(DOCKER_MAKE) exec CMD="cargo build --workspace --quiet && ./target/debug/clorraine build --release --profile hosted-amiga examples/amiga/optional-rtg.clo"

sdk-a1200-rtg: sdk-rtg-build
	docker/scripts/a1200-rtg-smoke.sh build/clorraine/optional-rtg/hosted-amiga/optional-rtg

sdk-a4000-rtg-piv: sdk-rtg-build
	docker/scripts/a4000-rtg-piv-smoke.sh build/clorraine/optional-rtg/hosted-amiga/optional-rtg

# Demo tool checks (host-only; not part of `check`/`verify`). The tool needs Node >= 22,
# which runs TypeScript directly. `make demo-check` type-checks and runs the tool tests;
# rendering the story (`make demo`) additionally needs Chrome, VHS, and the emulator.
demo-check:
	@test -d tools/demo/node_modules || (cd tools/demo && npm ci --silent)
	cd tools/demo && npx tsc --noEmit && node --test --experimental-test-coverage test/*.test.ts

# Public documentation site. `site-check` performs a clean install and a
# production build, which also fails on dead internal links. The site deploy is
# a separate GitHub Pages workflow; it is not part of `check`/`verify`.
site-dev:
	npm --prefix site run docs:dev

site-check:
	@command -v npm >/dev/null || { echo "site-check: Node.js 22+ and npm are required on PATH"; exit 2; }
	npm --prefix site ci --no-audit --no-fund
	npm --prefix site run docs:build

# Render the story video, the README gif, and the poster, then re-render the
# string-parser emulator chapter on its own as `demo/emulator.mp4`. Host-only: it needs
# Chrome, VHS, ffmpeg, and the emulator (X display + Kickstart in docker/.env), so it is
# kept out of `check`/`verify`.
demo:
	@test -d tools/demo/node_modules || (cd tools/demo && npm ci --silent)
	node tools/demo/src/cli.ts render demo/story.ts
	node tools/demo/src/cli.ts render demo/story.ts --only emulator --out demo/emulator.mp4

# Render the YouTube channel branding images into build/channel/. Host-only: it needs
# Chrome (headless), so it is kept out of `check`/`verify`.
channel-assets:
	@test -d tools/demo/node_modules || (cd tools/demo && npm ci --silent)
	node tools/demo/src/cli.ts channel

# Render the story at 1920x1080 for upload (the 1100x700 design pillarboxed). Host-only:
# it needs Chrome, VHS, ffmpeg, and the emulator, so it is kept out of `check`/`verify`.
demo-youtube:
	@test -d tools/demo/node_modules || (cd tools/demo && npm ci --silent)
	node tools/demo/src/cli.ts render demo/story.ts --size 1080 --out demo/demo-full-1080.mp4
	node tools/demo/src/cli.ts render demo/story.ts --size 1080 --only emulator --out demo/emulator-1080.mp4
