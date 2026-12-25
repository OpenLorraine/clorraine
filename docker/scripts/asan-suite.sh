#!/usr/bin/env bash
# Run every memory-safety suite under AddressSanitizer.
#
# The suites discover the sanitizer through the `RDC_ASAN` environment
# variable. This runner finds every test file that references it, runs each
# suite in its own bounded process without the Amiga tools, and reports the
# discovered count.
#
# The SDK image's GCC 12 ASan runtime intermittently fails at startup with a
# `DEADLYSIGNAL` loop when it links a PIE executable under the container's
# ASLR. A non-PIE link is stable. The suites build their ASan children by
# calling `cc`, so a temporary PATH wrapper adds `-no-pie` only to commands
# that request AddressSanitizer. Non-ASan builds pass through unchanged. The
# wrapper also links the defaults of `sanitizer-common.sh`, so a use of a returned
# stack frame is reported.
#
# Run inside the SDK container from the repository root:
#   docker/scripts/asan-suite.sh
#
# Environment overrides:
#   ASAN_SUITE_TIMEOUT       per-suite timeout in seconds (default: 1800)
#   SANITIZER_SUITE_THREADS  tests at a time (default: number of processors)
set -euo pipefail
cd "$(dirname "$0")/../.."

# A runaway probe must not fill the host temp filesystem or leave core files:
# cap any single file at 1 GiB and suppress core dumps.
ulimit -c 0 || true
ulimit -f 1048576 || true

suite_timeout="${ASAN_SUITE_TIMEOUT:-1800}"

real_cc="$(command -v cc)"
wrapper="$(mktemp -d)"
trap 'rm -rf "${wrapper}"' EXIT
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
esac
exec "${real_cc}" "\$@"
WRAPPER
chmod +x "${wrapper}/cc"
prove_asan_defaults "${wrapper}/cc" "${wrapper}" -fsanitize=address || { echo "asan: the defaults are not active" >&2; exit 2; }
hide_target_tools
export PATH="${wrapper}:${PATH}"
run_sanitizer_suites asan RDC_ASAN "${suite_timeout}"
