#!/usr/bin/env bash
# Run the run suites and the fuzzer smoke matrix with every droppable struct
# and fixed array released through a generated drop helper.
#
# The emitter keeps a small drop inline and releases a large one through a
# generated `static` helper. `CLORRAINE_FORCE_DROP_HELPERS=1` makes it use a
# helper for every droppable struct and fixed array, so every program these
# suites build exercises the helper path. The suites run unchanged: a
# temporary `cc` wrapper adds AddressSanitizer to their C99 program builds
# (never to the Rust link, which passes no `-std=c99`, and never to a
# freestanding build), so a leak, a double free, or a use after free in a
# helper fails their exit-code checks. A probe proves the sanitizer is active
# before any suite runs. The fuzzer smoke matrix then runs with the switch on
# its own host, sanitizer, and m68k legs. Two ownership suites join the run
# suites because they pass, return, and box owned fixed arrays and deep
# structs, the shapes whose drops go through array and struct helpers.
#
# Run inside the SDK container from the repository root:
#   docker/scripts/drop-helpers.sh
#
# Environment overrides:
#   DROP_HELPERS_SUITE_TIMEOUT  per-suite timeout in seconds (default: 900)
set -euo pipefail
cd "$(dirname "$0")/../.."

# A runaway probe must not fill the host temp filesystem or leave core files:
# cap any single file at 1 GiB and suppress core dumps.
ulimit -c 0 || true
ulimit -f 1048576 || true

suite_timeout="${DROP_HELPERS_SUITE_TIMEOUT:-900}"

real_cc="$(command -v cc)"
wrapper="$(mktemp -d)"
probe_dir="$(mktemp -d)"
trap 'rm -rf "${wrapper}" "${probe_dir}"' EXIT
# The SDK image's GCC 12 ASan runtime is unstable for PIE executables, so a
# sanitized link is non-PIE, as in `make asan`.
. docker/scripts/sanitizer-common.sh
build_asan_defaults "${real_cc}" "${wrapper}"
cat > "${wrapper}/cc" <<WRAPPER
#!/bin/sh
case " \$* " in
    *" -ffreestanding "*|*" -nostdlib "*)
        exec "${real_cc}" "\$@"
        ;;
    *"-fsanitize="*)
        exec "${real_cc}" "\$@" -no-pie
        ;;
    *" -c "*" -std=c99 "*|*" -std=c99 "*" -c "*)
        exec "${real_cc}" "\$@" -fsanitize=address -fno-omit-frame-pointer
        ;;
    *" -std=c99 "*)
        exec "${real_cc}" "\$@" -fsanitize=address -fno-omit-frame-pointer -no-pie "${wrapper}/asan-defaults.o"
        ;;
esac
exec "${real_cc}" "\$@"
WRAPPER
chmod +x "${wrapper}/cc"
prove_asan_defaults "${wrapper}/cc" "${wrapper}" || { echo "drop-helpers: the defaults are not active" >&2; exit 2; }

# Activation self-test: a use after free built through the wrapper must be
# reported, or the suites below would prove nothing.
cat > "${probe_dir}/uaf.c" <<'PROBE'
#include <stdlib.h>
int main(void) {
    volatile char *block = malloc(8);
    free((void *)block);
    return block[0];
}
PROBE
if ! PATH="${wrapper}:${PATH}" cc -std=c99 -O0 -g -o "${probe_dir}/uaf" "${probe_dir}/uaf.c"; then
    echo "drop-helpers: the activation probe did not build" >&2
    exit 2
fi
set +e
probe_output="$("${probe_dir}/uaf" 2>&1)"
set -e
if ! printf '%s' "${probe_output}" | grep -q 'heap-use-after-free'; then
    echo "drop-helpers: the activation probe did not report a use after free" >&2
    exit 2
fi

export CLORRAINE_FORCE_DROP_HELPERS=1
status=0
# Each suite with the sanitizer options it needs: a runtime fault ends the
# program without its cleanup by design, so that suite runs without leak
# detection and leaves fault signals to the program.
for entry in \
    "codegen_run_spec_test|detect_leaks=1" \
    "corpus_spec_test|detect_leaks=1" \
    "array_value_integrity_spec_test|detect_leaks=1" \
    "deep_type_walks_spec_test|detect_leaks=1" \
    "run_fault_spec_test|detect_leaks=0:handle_segv=0:handle_sigfpe=0:handle_abort=0"; do
    suite="${entry%%|*}"
    options="${entry#*|}"
    echo "drop-helpers: ${suite}"
    if ! timeout --kill-after=30 "${suite_timeout}" env PATH="${wrapper}:${PATH}" ASAN_OPTIONS="${options}" \
        cargo test --test "${suite}" -- --test-threads=2; then
        echo "drop-helpers: ${suite}: FAILED" >&2
        status=1
    fi
done

echo "drop-helpers: fuzz-smoke"
if ! python3 tools/fuzz/fuzz.py run --mode smoke; then
    echo "drop-helpers: fuzz-smoke: FAILED" >&2
    status=1
fi

echo "drop-helpers: 5 suites and fuzz-smoke"
exit "${status}"
