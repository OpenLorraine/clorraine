#!/usr/bin/env bash
# What the sanitizer runners share. Source this file from the repository root.
#
# AddressSanitizer leaves the check for uses of a stack frame after its function
# returned off, and the test suites set `ASAN_OPTIONS` themselves, so a runner
# cannot switch it on through the environment. The runtime also asks the program
# for defaults and merges `ASAN_OPTIONS` over them, so the runners link in one
# object that names the option:
#
#   1. build_asan_defaults CC DIR   writes DIR/asan-defaults.o.
#   2. The runner writes a `cc` wrapper that adds DIR/asan-defaults.o to every
#      sanitized link, which is any command without `-c`.
#   3. prove_asan_defaults WRAPPER DIR [FLAG...]   builds a program with that
#      wrapper, as a suite does, and fails unless its misuse is reported.
#
# hide_target_tools   takes the Amiga compilers and emulator off PATH. A
#   sanitizer sees host programs only, and `make check` runs the same suites
#   with those tools, so building and emulating the Amiga programs again under
#   each sanitizer costs more than half of the time and proves nothing. The
#   suites skip the legs whose tools are absent.
#
# run_sanitizer_suites NAME VARIABLE TIMEOUT   runs every suite that references
#   VARIABLE with it set, each in its own bounded process, and returns 1 when
#   one fails. SANITIZER_SUITE_THREADS sets how many tests run at a time
#   (default: the number of processors).

build_asan_defaults() {
    local cc="$1" dir="$2"
    cat > "${dir}/asan-defaults.c" <<'DEFAULTS'
const char *__asan_default_options(void);
const char *__asan_default_options(void) { return "detect_stack_use_after_return=1"; }
DEFAULTS
    "${cc}" -c -o "${dir}/asan-defaults.o" "${dir}/asan-defaults.c"
}

prove_asan_defaults() {
    local wrapper="$1" dir="$2" output
    shift 2
    cat > "${dir}/return.c" <<'PROBE'
static int *kept;
static void keep(void) {
    int local = 7;
    kept = &local;
}
int main(void) {
    keep();
    return *(volatile int *)kept == 7 ? 0 : 1;
}
PROBE
    "${wrapper}" -std=c99 -O0 -g -w "$@" -o "${dir}/return" "${dir}/return.c" || return 1
    output="$(ASAN_OPTIONS=detect_leaks=1 "${dir}/return" 2>&1)" && true
    case "${output}" in
        *stack-use-after-return*) return 0 ;;
    esac
    echo "the probe did not report a use of a returned stack frame" >&2
    return 1
}

hide_target_tools() {
    local dir kept="" tool
    local -a dirs
    IFS=: read -r -a dirs <<< "${PATH}"
    for dir in "${dirs[@]}"; do
        for tool in m68k-amigaos-gcc vc vamos; do
            if [ -x "${dir}/${tool}" ]; then continue 2; fi
        done
        kept="${kept:+${kept}:}${dir}"
    done
    export PATH="${kept}"
}

run_sanitizer_suites() {
    local name="$1" variable="$2" limit="$3" files file suite count=0 status=0
    local threads="${SANITIZER_SUITE_THREADS:-$(nproc)}"
    files="$(grep -l "${variable}" compiler/tests/*.rs | sort || true)"
    if [ -z "${files}" ]; then
        echo "${name}: no ${variable} suites discovered" >&2
        exit 2
    fi
    while IFS= read -r file; do
        suite="$(basename "${file}" .rs)"
        count=$((count + 1))
        echo "${name}: ${suite}"
        if ! timeout --kill-after=30 "${limit}" env "${variable}=1" \
            cargo test --test "${suite}" -- --test-threads="${threads}"; then
            echo "${name}: ${suite}: FAILED" >&2
            status=1
        fi
    done <<< "${files}"
    echo "${name}: ${count} suites"
    return "${status}"
}
