#!/usr/bin/env bash
# Run every suite that references RDC_UBSAN under UndefinedBehaviorSanitizer.
#
# The suites discover the sanitizer through the `RDC_UBSAN` environment
# variable. This runner finds every test file that references it, runs each
# suite in its own bounded process without the Amiga tools, and reports the
# discovered count. It also proves the leg is active: a known-overflow C probe
# must report `runtime error:` before any suite runs. The SDK image's GCC 12
# runtime is unstable for PIE executables, so a temporary `cc` wrapper adds
# `-no-pie` to sanitizer links.
#
# Run inside the SDK container from the repository root:
#   docker/scripts/ubsan-suite.sh
#
# Environment overrides:
#   UBSAN_SUITE_TIMEOUT      per-suite timeout in seconds (default: 1800)
#   SANITIZER_SUITE_THREADS  tests at a time (default: number of processors)
set -euo pipefail
cd "$(dirname "$0")/../.."

# A fault or sanitizer abort must not leave a core file in the tree, and a
# runaway probe must not fill the host temp filesystem: cap any single file at
# 1 GiB.
ulimit -c 0 || true
ulimit -f 1048576 || true

suite_timeout="${UBSAN_SUITE_TIMEOUT:-1800}"

real_cc="$(command -v cc)"
wrapper="$(mktemp -d)"
probe_dir="$(mktemp -d)"
trap 'rm -rf "${wrapper}" "${probe_dir}"' EXIT
. docker/scripts/sanitizer-common.sh
build_asan_defaults "${real_cc}" "${wrapper}"
cat > "${wrapper}/cc" <<WRAPPER
#!/bin/sh
case " \$* " in
    *"-fsanitize=address"*" -c "*|*" -c "*"-fsanitize=address"*)
        exec "${real_cc}" "\$@"
        ;;
    *"-fsanitize=address"*)
        exec "${real_cc}" "\$@" -no-pie "${wrapper}/asan-defaults.o"
        ;;
    *"-fsanitize=undefined"*)
        exec "${real_cc}" "\$@" -no-pie
        ;;
esac
exec "${real_cc}" "\$@"
WRAPPER
chmod +x "${wrapper}/cc"
prove_asan_defaults "${wrapper}/cc" "${wrapper}" -fsanitize=address,undefined || { echo "ubsan: the defaults are not active" >&2; exit 2; }

# Activation self-test. The probe exits 1 under -fno-sanitize-recover=all, so
# capture its status instead of letting `set -e` turn the expected failure into
# a runner failure.
cat > "${probe_dir}/overflow.c" <<'PROBE'
#include <limits.h>
int main(void) {
    volatile int value = INT_MAX;
    value = value + 1;
    return value == 0;
}
PROBE
if ! "${real_cc}" -std=c99 -O0 -g -fsanitize=undefined \
    -fno-sanitize-recover=all -no-pie \
    -o "${probe_dir}/overflow" "${probe_dir}/overflow.c"; then
    echo "ubsan: the activation probe did not build" >&2
    exit 2
fi
set +e
probe_output="$(ASAN_OPTIONS=detect_leaks=1 UBSAN_OPTIONS=print_stacktrace=0 \
    "${probe_dir}/overflow" 2>&1)"
set -e
if ! printf '%s' "${probe_output}" | grep -q 'runtime error:'; then
    echo "ubsan: the activation probe did not report undefined behavior" >&2
    exit 2
fi

hide_target_tools
export PATH="${wrapper}:${PATH}"
run_sanitizer_suites ubsan RDC_UBSAN "${suite_timeout}"
