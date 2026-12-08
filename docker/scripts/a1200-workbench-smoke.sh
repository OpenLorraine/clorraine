#!/usr/bin/env bash
# A1200/Kickstart 3.1 Workbench and services smoke.
#
# Boots a clean directory hard drive on a real A1200/KS3.1 under FS-UAE, starts
# the ROM-resident Workbench with the test-only fixture, runs the Workbench and
# services demos, posts the three AppMessages, asserts the report lines, and
# compares the native Workbench capture and AppIcon crop with the committed
# goldens. It then runs the repaint and resize probe with its test-only
# fixture, which covers, uncovers, and natively resizes the probe's sizable
# window and reads the repainted marker back from the screen. The gate starts
# its own private Xvfb display and needs no host input.
#
# Usage:
#   scripts/a1200-workbench-smoke.sh [workbench-binary] [services-binary]
#   CAPTURE_GOLDEN=1 scripts/a1200-workbench-smoke.sh [workbench] [services]
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
docker_dir="$(dirname "${script_dir}")"
repo_dir="$(dirname "${docker_dir}")"
cd "${repo_dir}"

workbench_bin="${1:-build/clorraine/workbench/hosted-amiga/workbench}"
services_bin="${2:-build/clorraine/services/hosted-amiga/services}"
start_bin="${START_BIN:-build/amiga-sdk/workbench-start}"
post_bin="${POST_BIN:-build/amiga-sdk/workbench-post}"
resize_bin="build/clorraine/wb-resize/hosted-amiga/wb-resize"
resize_driver_bin="build/amiga-sdk/wb-resize-driver"
golden="${repo_dir}/docs/amiga-sdk/a1200-workbench.png"
icon_golden="${repo_dir}/docs/amiga-sdk/a1200-workbench-icon.png"
expected_wb="wb: ok icon 1 win 1 menu 1 types 8 7 9 ids 7 8 9 users 42 43 44 classes 0 0 0 args 0 0 0"
expected_svc="svc: ok icon 3 exp 2 man 2011 prod 82 card 1 status 0 key 1"
expected_resize="wbresize: ok bad true refreshed true resized true painted true dw 100 dh 40"
expected_resize_driver="wbdriver: ok found 1 covered 1 drawn 1 widened 1"
work="${repo_dir}/build/amiga-sdk/a1200-workbench"
hd="${work}/hd"
work_rel="${work#"${repo_dir}/"}"
rom="${work}/ks31.rom"
container="clorraine-a1200-workbench-$$"
capture_golden="${CAPTURE_GOLDEN:-0}"
xvfb_num=$(( ($$ % 50) + 160 ))
while [ -e "/tmp/.X11-unix/X${xvfb_num}" ]; do
    xvfb_num=$((xvfb_num + 1))
done
xvfb_display=":${xvfb_num}"
xvfb_container="clorraine-$(basename "${BASH_SOURCE[0]}" .sh)-xvfb-$$"

for binary in "${workbench_bin}" "${services_bin}" "${start_bin}" "${post_bin}" \
    "${resize_bin}" "${resize_driver_bin}"; do
    if [ ! -f "${binary}" ]; then
        echo "a1200-workbench-smoke: missing binary: ${binary}" >&2
        echo "a1200-workbench-smoke: build it with make sdk-advanced-build" >&2
        exit 2
    fi
done
if [ ! -f "${docker_dir}/.env" ]; then
    echo "a1200-workbench-smoke: docker/.env is missing; run 'make -C docker init'" >&2
    exit 2
fi
if [ "${capture_golden}" != "1" ] && { [ ! -f "${golden}" ] || [ ! -f "${icon_golden}" ]; }; then
    echo "a1200-workbench-smoke: missing golden(s): ${golden}, ${icon_golden}" >&2
    echo "a1200-workbench-smoke: run with CAPTURE_GOLDEN=1 once" >&2
    exit 2
fi
for tool in convert compare identify import sha1sum python3; do
    command -v "${tool}" >/dev/null 2>&1 \
        || { echo "a1200-workbench-smoke: missing host tool '${tool}'" >&2; exit 2; }
done

set -a
# shellcheck disable=SC1090
. "${docker_dir}/.env"
set +a
image="${IMAGE:-clorraine-sdk:dev}"

cleanup() {
    docker rm -f "${container}" "${xvfb_container}" >/dev/null 2>&1 || true
    rm -f "/tmp/.X11-unix/X${xvfb_display#:}"
    rm -f "${rom}"
}
trap cleanup EXIT

rm -rf "${work}"
mkdir -p "${hd}/s"
cp "${workbench_bin}" "${hd}/wb-demo"
cp "${services_bin}" "${hd}/services"
cp "${start_bin}" "${hd}/workbench-start"
cp "${post_bin}" "${hd}/workbench-post"
cp "${resize_bin}" "${hd}/wb-resize"
cp "${resize_driver_bin}" "${hd}/wb-resize-driver"
# The repaint and resize probe runs after the Workbench demo, so the
# Workbench capture is unchanged; the fixture covers, uncovers, and resizes
# the probe's window while it runs. The fixture's `trace` run then waits until
# the probe's task has ended and logs its state once a second (wbprobe.txt),
# which the gate prints when a run does not finish (#242).
cat > "${hd}/s/startup-sequence" <<'EOF'
CNEXT:services >CNEXT:svc.txt
CNEXT:workbench-start >CNEXT:wb-start.txt
CNEXT:workbench-post >CNEXT:wb-post.txt
CNEXT:wb-resize-driver
CNEXT:wb-resize-driver trace
EOF

# Run Xvfb inside the SDK image so FS-UAE gets a compatible GLX context.
docker run -d --rm --name "${xvfb_container}" \
    -v /tmp/.X11-unix:/tmp/.X11-unix \
    "${image}" Xvfb "${xvfb_display}" \
    -screen 0 1280x720x24 -ac +extension GLX -noreset >/dev/null
for _ in $(seq 1 100); do
    [ -S "/tmp/.X11-unix/X${xvfb_display#:}" ] && break
    sleep 0.1
done
if [ ! -S "/tmp/.X11-unix/X${xvfb_display#:}" ]; then
    echo "$(basename "$0"): the private Xvfb did not start" >&2
    docker logs "${xvfb_container}" >&2 2>/dev/null || true
    exit 1
fi
export DISPLAY="${xvfb_display}"
unset XAUTHORITY

# Decrypt the licensed Cloanto ROM locally. The official A1200 Kickstart 3.1
# SHA-1 is e21545723fe8374e91342617604f1b3d703094f1.
(
    cd "${docker_dir}"
    docker compose -p clorraine --env-file .env -f compose.yaml run --rm -T dev \
        python3 -c "from amitools.rom.kickrom import Loader; data = Loader.load('/amiga/roms/amiga-os-310-a1200.rom', '/amiga/roms/rom.key'); open('/work/${work_rel}/ks31.rom', 'wb').write(data)"
)
sha1="$(sha1sum "${rom}" | awk '{print $1}')"
if [ "${sha1}" != "e21545723fe8374e91342617604f1b3d703094f1" ]; then
    echo "a1200-workbench-smoke: decrypted ROM has unexpected SHA-1 ${sha1}" >&2
    exit 1
fi

docker run --rm --name "${container}" \
    -e DISPLAY="${xvfb_display}" \
    -e SDL_VIDEO_X11_XINPUT2=0 \
    -v "${repo_dir}":/work \
    -v "${AMIGA_DATA}":/amiga:ro \
    -v /tmp/.X11-unix:/tmp/.X11-unix \
    "${image}" fs-uae \
    --amiga-model=A1200 \
    --chip-memory=2048 --fast-memory=0 --slow-memory=0 \
    --kickstart-file="/work/${work_rel}/ks31.rom" \
    --hard-drive-0="/work/${work_rel}/hd" \
    --hard-drive-0-label=CNEXT \
    --hard-drive-0-priority=0 \
    --window-width=640 --window-height=256 \
    --window-border=0 \
    --scale-x=1 --scale-y=1 \
    --crop=1 \
    > "${work}/fs-uae.log" 2>&1 &
runner=$!

# The loop ends as soon as every report is in. The bound is generous because
# the resize probe reports only about three emulated seconds after the
# driver's resize, and emulation slows on a loaded host.
ready=0
for _ in $(seq 1 180); do
    sleep 1
    if [ -f "${hd}/svc.txt" ] &&
       grep -aq '^startwb 1 screen [1-9a-f]' "${hd}/wb-start.txt" 2>/dev/null &&
       grep -aq '^ready$' "${hd}/wb-ready.txt" 2>/dev/null &&
       grep -aq '^wb: ok ' "${hd}/wb.txt" 2>/dev/null &&
       grep -aq '^posted$' "${hd}/wb-post.txt" 2>/dev/null &&
       grep -aq '^done$' "${hd}/wb-done.txt" 2>/dev/null &&
       grep -aq '^svc: ok ' "${hd}/svc.txt" 2>/dev/null &&
       grep -aq '^wbdriver: ' "${hd}/wbdriver.txt" 2>/dev/null &&
       grep -aq '^wbresize: ' "${hd}/wbresize.txt" 2>/dev/null; then
        ready=1
        break
    fi
done

sleep 1
# A run that did not finish keeps a picture of the emulator's screen, so a
# requester or a crash can be seen.
if [ "${ready}" -ne 1 ]; then
    import -display "${xvfb_display}" -window root "${work}/stuck.png" 2>/dev/null || true
fi
docker stop -t 8 "${container}" >/dev/null 2>&1 || true
wait "${runner}" 2>/dev/null || true

if [ "${ready}" -ne 1 ]; then
    echo "a1200-workbench-smoke: the run did not finish" >&2
    if [ -f "${work}/stuck.png" ]; then
        echo "a1200-workbench-smoke: the emulator's last screen: ${work}/stuck.png" >&2
    fi
    for file in wb-start.txt wb-ready.txt wb.txt wb-post.txt wb-done.txt svc.txt \
        wbresize.txt wbdriver.txt wbprobe.txt; do
        if [ -f "${hd}/${file}" ]; then
            echo "--- ${file}" >&2
            cat "${hd}/${file}" >&2
        fi
    done
    tail -20 "${work}/fs-uae.log" >&2 || true
    # The emulated system has been seen to stall in about one run in six,
    # with a plain C probe as well as the Clorraine one (#242). A run that did
    # not finish is retried once, in a fresh emulator, after its diagnostics
    # are kept beside the work directory; a regression fails both attempts.
    if [ "${A1200_WORKBENCH_ATTEMPT:-1}" = "1" ]; then
        rm -rf "${work}-attempt1"
        cp -r "${work}" "${work}-attempt1" 2>/dev/null || true
        echo "a1200-workbench-smoke: retrying once; the first attempt is kept in ${work}-attempt1" >&2
        cleanup
        A1200_WORKBENCH_ATTEMPT=2 "${BASH_SOURCE[0]}" "$@"
        exit $?
    fi
    exit 1
fi

actual_wb="$(tr -d '\r' < "${hd}/wb.txt")"
actual_svc="$(tr -d '\r' < "${hd}/svc.txt")"
posted="$(tr -d '\r' < "${hd}/wb-post.txt")"
done="$(tr -d '\r' < "${hd}/wb-done.txt")"
if [ "${actual_wb}" != "${expected_wb}" ]; then
    echo "a1200-workbench-smoke: Workbench report mismatch" >&2
    echo "  expected: ${expected_wb}" >&2
    echo "  actual:   ${actual_wb}" >&2
    exit 1
fi
if [ "${actual_svc}" != "${expected_svc}" ]; then
    echo "a1200-workbench-smoke: services report mismatch" >&2
    echo "  expected: ${expected_svc}" >&2
    echo "  actual:   ${actual_svc}" >&2
    exit 1
fi
if [ "${done}" != "done" ]; then
    echo "a1200-smoke: demo did not finish cleanup" >&2
    exit 1
fi
if [ "${posted}" != "posted" ]; then
    echo "a1200-workbench-smoke: fixture did not report posted" >&2
    exit 1
fi
actual_resize="$(tr -d '\r' < "${hd}/wbresize.txt" | sed -n 1p)"
actual_resize_driver="$(tr -d '\r' < "${hd}/wbdriver.txt")"
if [ "${actual_resize}" != "${expected_resize}" ] ||
   [ "${actual_resize_driver}" != "${expected_resize_driver}" ]; then
    echo "a1200-workbench-smoke: repaint/resize report mismatch" >&2
    echo "  expected: ${expected_resize}" >&2
    echo "  actual:   ${actual_resize}" >&2
    echo "  expected: ${expected_resize_driver}" >&2
    echo "  actual:   ${actual_resize_driver}" >&2
    sed -n 2p "${hd}/wbresize.txt" >&2 || true
    exit 1
fi

# The capture must record the Kickstart 2.0-3.1 default palette (0AAA 0000
# 0FFF 068B) for its first four pens. This is checked before any golden is
# compared or rewritten, so a golden can never pin wrong colours.
palette="$(python3 "${script_dir}/cscr2png.py" "${hd}/workbench.cscr" "${work}/palette.png" --palette 4 | tr '\n' ' ')"
if [ "${palette}" != "aaaaaa 000000 ffffff 6688bb " ]; then
    echo "a1200-workbench-smoke: the capture's palette is '${palette}', not the default 'aaaaaa 000000 ffffff 6688bb'" >&2
    exit 1
fi
python3 "${script_dir}/cscr2png.py" "${hd}/workbench.cscr" "${work}/workbench.png" --scale 2
colors="$(identify -format '%k' "${work}/workbench.png" 2>/dev/null || echo 0)"
if [ "${colors}" -lt 2 ] 2>/dev/null; then
    echo "a1200-workbench-smoke: the Workbench capture is blank" >&2
    exit 1
fi
convert "${work}/workbench.png" -crop 160x120+800+280 +repage "${work}/icon.png"

if [ "${capture_golden}" = "1" ]; then
    mkdir -p "$(dirname "${golden}")"
    cp "${work}/workbench.png" "${golden}"
    cp "${work}/icon.png" "${icon_golden}"
    echo "a1200-workbench-smoke: captured ${golden} and ${icon_golden}"
    exit 0
fi

metric="$(compare -metric AE "${work}/workbench.png" "${golden}" null: 2>&1 || true)"
metric="${metric%% *}"
if [ "${metric}" != "0" ]; then
    echo "a1200-workbench-smoke: Workbench capture differs (AE=${metric})" >&2
    exit 1
fi
icon_metric="$(compare -metric AE "${work}/icon.png" "${icon_golden}" null: 2>&1 || true)"
icon_metric="${icon_metric%% *}"
if [ "${icon_metric}" != "0" ]; then
    echo "a1200-workbench-smoke: AppIcon crop differs (AE=${icon_metric})" >&2
    exit 1
fi

echo "a1200-workbench-smoke: OK (${actual_wb}; ${actual_svc}; ${actual_resize}; ${actual_resize_driver}; ${golden})"
