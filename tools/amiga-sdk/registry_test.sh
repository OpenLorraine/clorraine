#!/usr/bin/env bash
# Tests for the Amiga SDK registry tooling.
#
# The registry is the long-lived source of truth, so its validator must reject
# malformed rows instead of silently accepting them. This script uses only
# POSIX shell tools and a temporary copy of the registry; it never edits the
# tracked files.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tool="${repo_root}/tools/amiga-sdk/registry.sh"
registry="${repo_root}/docs/amiga-sdk/registry.tsv"
bundles="${repo_root}/docs/amiga-sdk/bundles.tsv"
coverage="${repo_root}/docs/amiga-sdk/coverage.md"

if [ ! -x "${tool}" ]; then
    echo "registry_test: missing executable ${tool}" >&2
    exit 1
fi

tmp_root="${CODEOPS_TMPDIR:-${TMPDIR:-/tmp}}"
scratch="$(mktemp -d "${tmp_root}/clorraine-registry-test.XXXXXX")"
trap 'rm -rf "${scratch}"' EXIT

fail() {
    echo "registry_test: $*" >&2
    exit 1
}

# The committed registry and generated coverage must agree.
"${tool}" check
"${tool}" coverage > "${scratch}/coverage.md"
diff -u "${coverage}" "${scratch}/coverage.md" >/dev/null \
    || fail "coverage.md is stale; run 'make sdk-registry'"

# A duplicate id is rejected.
cp "${registry}" "${scratch}/duplicate.tsv"
awk -F '\t' 'NR == 1 { print; next } NR == 2 { print; print; next } { print }' \
    "${registry}" > "${scratch}/duplicate.tsv"
if REGISTRY_FILE="${scratch}/duplicate.tsv" BUNDLES_FILE="${bundles}" \
    "${tool}" check >/dev/null 2>&1; then
    fail "a duplicate id was accepted"
fi

# An unknown status is rejected.
awk -F '\t' 'NR == 1 { print; next } NR == 2 { $9 = "made-up"; print; next } { print }' \
    "${registry}" > "${scratch}/status.tsv"
if REGISTRY_FILE="${scratch}/status.tsv" BUNDLES_FILE="${bundles}" \
    "${tool}" check >/dev/null 2>&1; then
    fail "an unknown status was accepted"
fi

# A missing dependency is rejected.
awk -F '\t' 'NR == 1 { print; next } NR == 2 { $10 = "SDK-NOPE-999"; print; next } { print }' \
    "${registry}" > "${scratch}/dependency.tsv"
if REGISTRY_FILE="${scratch}/dependency.tsv" BUNDLES_FILE="${bundles}" \
    "${tool}" check >/dev/null 2>&1; then
    fail "a missing dependency was accepted"
fi

# An unknown bundle is rejected.
awk -F '\t' 'NR == 1 { print; next } NR == 2 { $2 = "not-a-bundle"; print; next } { print }' \
    "${registry}" > "${scratch}/bundle.tsv"
if REGISTRY_FILE="${scratch}/bundle.tsv" BUNDLES_FILE="${bundles}" \
    "${tool}" check >/dev/null 2>&1; then
    fail "an unknown bundle was accepted"
fi

# A must row cannot be out-of-scope.
awk -F '\t' 'NR == 1 { print; next } NR == 2 { $5 = "must"; $9 = "out-of-scope"; print; next } { print }' \
    "${registry}" > "${scratch}/must-scope.tsv"
if REGISTRY_FILE="${scratch}/must-scope.tsv" BUNDLES_FILE="${bundles}" \
    "${tool}" check >/dev/null 2>&1; then
    fail "a must/out-of-scope row was accepted"
fi

# A done row without acceptance or evidence is rejected (both missing, and one missing).
for variant in both one; do
    if [ "${variant}" = "both" ]; then
        awk -F '\t' 'NR == 1 { print; next } NR == 2 { $9 = "done"; $11 = "-"; $12 = "-"; print; next } { print }' \
            "${registry}" > "${scratch}/done-${variant}.tsv"
    else
        awk -F '\t' 'NR == 1 { print; next } NR == 2 { $9 = "done"; $11 = "-"; $12 = "evidence"; print; next } { print }' \
            "${registry}" > "${scratch}/done-${variant}.tsv"
    fi
    if REGISTRY_FILE="${scratch}/done-${variant}.tsv" BUNDLES_FILE="${bundles}" \
        "${tool}" check >/dev/null 2>&1; then
        fail "a done row without ${variant} acceptance/evidence was accepted"
    fi
done

# Every bundle gets an issue body with at least one checklist row.
"${tool}" issues "${scratch}/issues"
bundle_count="$(awk -F '\t' 'NR > 1 && NF > 0 && $1 !~ /^#/ { n++ } END { print n + 0 }' "${bundles}")"
body_count="$(find "${scratch}/issues" -type f -name '*.md' | wc -l | tr -d ' ')"
[ "${body_count}" -eq "${bundle_count}" ] \
    || fail "expected ${bundle_count} issue bodies, got ${body_count}"
for body in "${scratch}/issues"/*.md; do
    grep -q '^- \[[ x]\] `SDK-' "${body}" \
        || fail "issue body ${body} has no capability checklist"
done

# The checks below collect every problem before failing, so one run names
# each schema, renderer, and data mismatch on its own.
problems=0
problem() {
    echo "registry_test: $*" >&2
    problems=$((problems + 1))
}

# Kickstart 2.04 (V37) is a valid minimum in each TSV, with the other file
# left as committed.
awk -F '\t' -v OFS='\t' 'NR == 1 { print; next } NR == 2 { $7 = "2.04"; print; next } { print }' \
    "${registry}" > "${scratch}/os-registry.tsv"
REGISTRY_FILE="${scratch}/os-registry.tsv" BUNDLES_FILE="${bundles}" \
    "${tool}" check >/dev/null 2>&1 \
    || problem "a capability with min_os 2.04 was rejected"
awk -F '\t' -v OFS='\t' 'NR == 1 { print; next } NR == 2 { $4 = "2.04"; print; next } { print }' \
    "${bundles}" > "${scratch}/os-bundles.tsv"
REGISTRY_FILE="${registry}" BUNDLES_FILE="${scratch}/os-bundles.tsv" \
    "${tool}" check >/dev/null 2>&1 \
    || problem "a bundle with min_os 2.04 was rejected"

# The per-capability table shows every row's own minimum.
grep -qxF '| ID | Capability | Priority | Min OS | Status | Acceptance |' "${scratch}/coverage.md" \
    || problem "the per-capability table has no Min OS column"
awk -F '\t' 'NR > 1 && NF > 0 && $1 !~ /^#/ {
        cap = $4; gsub(/\|/, "\\|", cap)
        printf "| %s | %s | %s | %s | %s | %s |\n", $1, cap, $5, $7, $9, $11
    }' "${registry}" > "${scratch}/capability-rows.md"
missing_rows=0
while IFS= read -r row; do
    grep -qxF -- "${row}" "${scratch}/coverage.md" || missing_rows=$((missing_rows + 1))
done < "${scratch}/capability-rows.md"
[ "${missing_rows}" -eq 0 ] \
    || problem "${missing_rows} capability rows do not render with their min_os"

# The API minimums: the V37 rows, Bundle 8, and the V36 and V39 controls.
min_os_of() {
    awk -F '\t' -v id="$1" '$1 == id { print $7 }' "${registry}"
}
for id in SDK-INT-010 SDK-WBK-001 SDK-WBK-002 SDK-WBK-008 SDK-WBK-009 \
    SDK-TXT-005 SDK-INT-006 SDK-INT-007 SDK-EXE-010 SDK-WBK-003; do
    [ "$(min_os_of "${id}")" = "2.04" ] || problem "${id} min_os is $(min_os_of "${id}"), not 2.04"
done
for control in SDK-DOS-004:2.0 SDK-EXE-011:2.0 SDK-EXE-007:3.0; do
    id="${control%%:*}"
    [ "$(min_os_of "${id}")" = "${control#*:}" ] \
        || problem "${id} min_os is $(min_os_of "${id}"), not ${control#*:}"
done
bundle_os_of() {
    awk -F '\t' -v id="$1" '$1 == id { print $4 }' "${bundles}"
}
[ "$(bundle_os_of 8-workbench)" = "2.04" ] || problem "Bundle 8 min_os is $(bundle_os_of 8-workbench), not 2.04"
[ "$(bundle_os_of 9-optional)" = "1.3" ] || problem "Bundle 9 min_os is $(bundle_os_of 9-optional), not 1.3"

# The public coverage page agrees with the registry for Bundle 8 and the total.
site_page="${repo_root}/site/amiga/sdk-coverage.md"
read -r wbk_done wbk_total all_done all_total < <(awk -F '\t' '
    NR > 1 && NF > 0 && $1 !~ /^#/ {
        all++; if ($9 == "done") done_all++
        if ($2 == "8-workbench") { wbk++; if ($9 == "done") done_wbk++ }
    }
    END { print done_wbk + 0, wbk + 0, done_all + 0, all + 0 }' "${registry}")
grep -qxF "| 8 — Workbench | advanced | $(bundle_os_of 8-workbench) | ${wbk_done} | ${wbk_total} |" "${site_page}" \
    || problem "the public Bundle 8 row does not match the registry"
grep -qxF "| **Total** | | | **${all_done}** | **${all_total}** |" "${site_page}" \
    || problem "the public total does not match the registry"

[ "${problems}" -eq 0 ] || fail "${problems} problem(s)"

echo "registry_test: OK (${bundle_count} bundles)"
