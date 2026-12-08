#!/usr/bin/env bash
# A1200/Kickstart 3.1 datatypes, network, and AmigaGuide smoke.
#
# Boots a clean directory HD with the licensed Workbench 3.1 libraries and
# classes, starts Workbench with the test fixture, runs the ILBM datatypes
# viewer, a TCP echo round-trip, and an AmigaGuide async context. The network
# leg uses FS-UAE's emulated bsdsocket.library with a host echo peer.
#
# The crash-safety and protocol probes run after those legs, each redirected
# to its own file. Last, the test-only interrupt-chain fixture runs the
# interrupt probe synchronously with its own servers below the probe's on the
# VBlank and ports chains; the probe's servers must leave every interrupt
# unclaimed, so the counts must match (irq-chain-check.sh). The
# startup-sequence then writes done.txt. A probe that crashes or hangs the
# machine stops everything after it, so the gate waits for done.txt, then for
# the HD tree to settle, and reports every missing file by name.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
docker_dir="$(dirname "${script_dir}")"
repo_dir="$(dirname "${docker_dir}")"
cd "${repo_dir}"

# shellcheck disable=SC1091
. "${script_dir}/workbench-media.sh"
# shellcheck disable=SC1091
. "${script_dir}/irq-chain-check.sh"

expected_dt="dt: ok w 320 h 200 depth 4 colors 16"
expected_net="net: ok send 5 recv 5"
expected_guide="guide: ok msg 1 result 0"
work="${repo_dir}/build/amiga-sdk/a1200-addons"
hd="${work}/hd"
work_rel="${work#${repo_dir}/}"
rom="${work}/ks31.rom"
start_bin="${START_BIN:-build/amiga-sdk/workbench-start}"
irq_chain_bin="build/amiga-sdk/irq-chain"
walker_bin="build/amiga-sdk/walker"
irq_probe_bin="build/clorraine/irq-probe/hosted-amiga/irq-probe"
container="clorraine-a1200-addons-$$"
net_port=12345
xvfb_num=$(( ($$ % 50) + 200 ))
while [ -e "/tmp/.X11-unix/X${xvfb_num}" ]; do
    xvfb_num=$((xvfb_num + 1))
done
xvfb_display=":${xvfb_num}"
xvfb_container="clorraine-$(basename "${BASH_SOURCE[0]}" .sh)-xvfb-$$"
peer_pid=""

# The crash-safety and protocol probes, in run order; text-offscreen runs
# last of them because a probe that hangs the machine stops every line after
# it. clip-raw reads the clipboard while unit 0 still holds no clip: that
# empty read is the one that used to hold off every later write. clip-reject
# checks that a raw clip is refused and a clear leaves the empty FTXT clip.
# clip-text writes and reads text clips through the FTXT/CHRS helpers.
# dt-order draws a picture on a custom screen that closes before the picture
# is disposed; the screen must release it first, so a later draw is false.
# card-twice
# asks for card.resource twice; asking must not remove it. Each entry is
# `<probe>|<result file>|<expected line>`; the Makefile recipe builds every
# probe from examples/robustness/crash-safety/ and protocol/ before this
# script runs.
PROBES=(
    "pubscreen-wb|pub.txt|pub: ok unknown false wb true"
    "region-free|region.txt|region: ok same 3"
    "guide-late|guidelate.txt|guidelate: ok type 0"
    "clip-raw|clipraw.txt|clipraw: ok w2 true"
    "clip-iff|clipiff.txt|clip: ok r1 8 r2 24 r3 24 c 109"
    "clip-reject|clipreject.txt|clipreject: ok w1 false w2 true r1 24 r2 12"
    "clip-text|cliptext.txt|cliptext: ok w true r1 32 t1 12 same true cut 2 r2 24 pad true t2 3 t3 0 t4 2 hi true t5 -1"
    "dt-order|dtorder.txt|dtorder: ok first true again false"
    "card-twice|card.txt|card: ok a true b true"
    "text-offscreen|text.txt|text: ok after"
)

probe_bin() {
    printf 'build/clorraine/%s/hosted-amiga/%s' "$1" "$1"
}

for bin in \
    build/clorraine/optional-datatypes/hosted-amiga/optional-datatypes \
    build/clorraine/optional-network/hosted-amiga/optional-network \
    build/clorraine/optional-guide/hosted-amiga/optional-guide; do
    if [ ! -f "${bin}" ]; then
        echo "a1200-addons-smoke: missing binary: ${bin}" >&2
        exit 2
    fi
done
for entry in "${PROBES[@]}"; do
    bin="$(probe_bin "${entry%%|*}")"
    if [ ! -f "${bin}" ]; then
        echo "a1200-addons-smoke: missing probe: ${bin}" >&2
        exit 2
    fi
done
for bin in "${irq_chain_bin}" "${irq_probe_bin}" "${walker_bin}"; do
    if [ ! -f "${bin}" ]; then
        echo "a1200-addons-smoke: missing ${bin}; run make sdk-a1200-addons" >&2
        exit 2
    fi
done
if [ ! -f "${start_bin}" ]; then
    echo "a1200-addons-smoke: missing fixture: ${start_bin}" >&2
    echo "a1200-addons-smoke: build it with make sdk-advanced-build" >&2
    exit 2
fi
if [ ! -f "${docker_dir}/.env" ]; then
    echo "a1200-addons-smoke: docker/.env is missing" >&2
    exit 2
fi
for tool in convert compare identify sha1sum python3; do
    command -v "${tool}" >/dev/null 2>&1 \
        || { echo "a1200-addons-smoke: missing host tool '${tool}'" >&2; exit 2; }
done

set -a
# shellcheck disable=SC1090
. "${docker_dir}/.env"
set +a
image="${IMAGE:-clorraine-sdk:dev}"

cleanup() {
    docker rm -f "${container}" "${xvfb_container}" >/dev/null 2>&1 || true
    if [ -n "${peer_pid}" ]; then
        kill "${peer_pid}" >/dev/null 2>&1 || true
        wait "${peer_pid}" 2>/dev/null || true
    fi
    rm -f "/tmp/.X11-unix/X${xvfb_display#:}"
    rm -f "${rom}"
}
trap cleanup EXIT

rm -rf "${work}"
mkdir -p "${hd}/s"
wb_dirs "${hd}"
stage31="$(wb_stage /amiga/adf/amiga-os-310-workbench.adf "${work}/stage31")"
wb_copy "${stage31}" "${hd}" Libs Devs C Classes
stage31fonts="$(wb_stage_any /amiga/adf/amiga-os-310-fonts.adf "${work}/stage31fonts")"
wb_copy "${stage31fonts}" "${hd}" Fonts

cp build/clorraine/optional-datatypes/hosted-amiga/optional-datatypes \
    "${hd}/optional-datatypes"
cp build/clorraine/optional-network/hosted-amiga/optional-network \
    "${hd}/optional-network"
cp build/clorraine/optional-guide/hosted-amiga/optional-guide \
    "${hd}/optional-guide"
cp "${start_bin}" "${hd}/workbench-start"
chmod +x "${hd}/workbench-start"
cp examples/amiga/assets/clorraine.ilbm "${hd}/image.ilbm"
cp examples/amiga/hello.guide "${hd}/hello.guide"
for entry in "${PROBES[@]}"; do
    name="${entry%%|*}"
    cp "$(probe_bin "${name}")" "${hd}/${name}"
done
cp "${irq_chain_bin}" "${hd}/irq-chain"
cp "${walker_bin}" "${hd}/walker"
cp "${irq_probe_bin}" "${hd}/irq-probe"
chmod +x "${hd}/irq-chain"

{
    wb_assigns "${hd}"
    cat <<'EOF'
CNEXT:C/AddDataTypes REFRESH QUIET
CNEXT:optional-network >CNEXT:net.txt
CNEXT:workbench-start >CNEXT:wb-start.txt
CNEXT:optional-datatypes >CNEXT:dt.txt
CNEXT:optional-guide >CNEXT:guide.txt
EOF
    for entry in "${PROBES[@]}"; do
        IFS='|' read -r name file _ <<< "${entry}"
        # dt-order must leave no screen or window behind: the test-only
        # walker counts both before and after it.
        if [ "${name}" = "dt-order" ]; then
            echo "CNEXT:walker before >CNEXT:dtorder.wb"
        fi
        echo "CNEXT:${name} >CNEXT:${file}"
        if [ "${name}" = "dt-order" ]; then
            echo "CNEXT:walker after >CNEXT:dtorder.wa"
        fi
    done
    echo "CNEXT:irq-chain >CNEXT:irqchain.txt \"CNEXT:irq-probe >CNEXT:irq.txt\""
    echo "Echo >CNEXT:done.txt \"done\""
} > "${hd}/s/startup-sequence"

(
    cd "${docker_dir}"
    docker compose -p clorraine --env-file .env -f compose.yaml run --rm -T dev \
        python3 -c "from amitools.rom.kickrom import Loader; data = Loader.load('/amiga/roms/amiga-os-310-a1200.rom', '/amiga/roms/rom.key'); open('/work/${work_rel}/ks31.rom', 'wb').write(data)"
)
sha1="$(sha1sum "${rom}" | awk '{print $1}')"
if [ "${sha1}" != "e21545723fe8374e91342617604f1b3d703094f1" ]; then
    echo "a1200-addons-smoke: decrypted ROM has unexpected SHA-1 ${sha1}" >&2
    exit 1
fi

# The emulated bsdsocket library proxies guest connect() to the host, so the
# echo peer binds 127.0.0.1 and the FS-UAE container runs on the host network.
python3 - "${net_port}" > "${work}/echo.log" 2>&1 <<'PY' &
import socket
import sys
import time

port = int(sys.argv[1])
server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("127.0.0.1", port))
server.listen(4)
server.settimeout(90)
for _ in range(8):
    try:
        conn, _ = server.accept()
        print("accepted", flush=True)
    except OSError as error:
        print("accept-error", error, flush=True)
        break
    conn.settimeout(10)
    data = b""
    try:
        while len(data) < 5:
            chunk = conn.recv(5 - len(data))
            if not chunk:
                break
            data += chunk
        print("read", len(data), flush=True)
        if data:
            conn.sendall(data)
            print("echoed", len(data), flush=True)
    except OSError as error:
        print("recv-error", error, flush=True)
    time.sleep(0.5)
    conn.close()
server.close()
PY
peer_pid=$!
sleep 1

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

docker run --rm --name "${container}" --network host \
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
    --bsdsocket_library=1 \
    --window-width=640 --window-height=256 --window-border=0 \
    --scale-x=1 --scale-y=1 --crop=1 \
    > "${work}/fs-uae.log" 2>&1 &
runner=$!

# done.txt is the last line of the startup-sequence, so it means every leg and
# probe ran. A redirect creates its file when the command starts, so wait for
# the HD tree to stay unchanged for three seconds before stopping.
for _ in $(seq 1 240); do
    sleep 1
    [ -f "${hd}/done.txt" ] && break
done
# A file can vanish while find walks the live HD; that only changes the sum.
tree_sum() {
    { find "${hd}" -type f -printf '%P %s %T@\n' 2>/dev/null || true; } | sort | sha1sum
}
last_sum=""
stable=0
for _ in $(seq 1 30); do
    sum="$(tree_sum)"
    if [ "${sum}" = "${last_sum}" ]; then
        stable=$((stable + 1))
        [ "${stable}" -ge 3 ] && break
    else
        stable=0
        last_sum="${sum}"
    fi
    sleep 1
done
docker stop -t 8 "${container}" >/dev/null 2>&1 || true
wait "${runner}" 2>/dev/null || true
kill "${peer_pid}" >/dev/null 2>&1 || true
wait "${peer_pid}" 2>/dev/null || true
peer_pid=""

for file in wb-start.txt dt.txt net.txt guide.txt; do
    if [ ! -f "${hd}/${file}" ]; then
        echo "a1200-addons-smoke: missing ${file}" >&2
        tail -20 "${work}/fs-uae.log" >&2 || true
        exit 1
    fi
done
line() { tr -d '\r' < "$1"; }
check() {
    local file="$1" expected="$2"
    local actual
    actual="$(line "${hd}/${file}")"
    if [ "${actual}" != "${expected}" ]; then
        echo "a1200-addons-smoke: ${file} mismatch" >&2
        echo "  expected: ${expected}" >&2
        echo "  actual:   ${actual}" >&2
        exit 1
    fi
}
check dt.txt "${expected_dt}"
check net.txt "${expected_net}"
check guide.txt "${expected_guide}"
if ! grep -aq '^startwb 1 screen [1-9a-f]' "${hd}/wb-start.txt"; then
    echo "a1200-addons-smoke: Workbench did not start" >&2
    cat "${hd}/wb-start.txt" >&2 || true
    exit 1
fi

# Every probe is checked, so one red run names all of its failures.
status=0
# The custom screen dt-order draws on must really close: a CloseScreen that
# fails because a window is still open would leave both counts higher.
counts() {
    sed -n 's/.* \(screens [0-9]* windows [0-9]*\) .*/\1/p' "$1" 2>/dev/null | head -1
}
dt_before="$(counts "${hd}/dtorder.wb")"
dt_after="$(counts "${hd}/dtorder.wa")"
if [ -z "${dt_before}" ] || [ "${dt_before}" != "${dt_after}" ]; then
    echo "a1200-addons-smoke: dt-order: screens/windows before '${dt_before}', after '${dt_after}'" >&2
    status=1
fi
for entry in "${PROBES[@]}"; do
    IFS='|' read -r name file expected <<< "${entry}"
    if [ ! -f "${hd}/${file}" ]; then
        echo "a1200-addons-smoke: ${name}: missing ${file}" >&2
        status=1
        continue
    fi
    actual="$(line "${hd}/${file}")"
    if [ "${actual}" != "${expected}" ]; then
        echo "a1200-addons-smoke: ${name}: ${file} mismatch" >&2
        echo "  expected: ${expected}" >&2
        echo "  actual:   ${actual}" >&2
        status=1
    fi
done
if [ ! -f "${hd}/irq.txt" ] || [ ! -f "${hd}/irqchain.txt" ]; then
    echo "a1200-addons-smoke: irq-probe: missing irq.txt or irqchain.txt" >&2
    status=1
elif ! irq_chain_check "a1200-addons-smoke: irq-probe" "$(line "${hd}/irq.txt")" "$(line "${hd}/irqchain.txt")"; then
    status=1
fi
# The datatypes demo draws the ILBM, remapped to its custom screen's colours,
# into its window and saves the screen. A draw that renders nothing leaves the
# window's inner area one background colour; the picture covers a large part
# of it. The capture is then compared with its golden, which was checked by
# eye against the picture (CAPTURE_GOLDEN=1 rewrites it).
dt_golden="${repo_dir}/docs/amiga-sdk/a1200-datatypes.png"
if [ "$(head -c 4 "${hd}/a1200-datatypes.cscr" 2>/dev/null)" != "CSCR" ]; then
    echo "a1200-addons-smoke: datatypes: a1200-datatypes.cscr is not a CSCR capture" >&2
    status=1
else
    python3 "${script_dir}/cscr2png.py" "${hd}/a1200-datatypes.cscr" "${work}/datatypes.png" >/dev/null
    # Inner area of the 320x200 window, in screen pixels: below the title bar
    # and inside the borders.
    convert "${work}/datatypes.png" -crop 300x170+10+20 +repage "${work}/datatypes-inner.png"
    background="$(convert "${work}/datatypes-inner.png" -format '%[pixel:p{0,0}]' info:)"
    convert -size 300x170 "xc:${background}" "${work}/datatypes-blank.png"
    differing="$(compare -metric AE "${work}/datatypes-inner.png" "${work}/datatypes-blank.png" null: 2>&1 || true)"
    differing="${differing%% *}"
    if [ "${differing}" -lt 2550 ] 2>/dev/null; then
        echo "a1200-addons-smoke: datatypes: the picture was not drawn (${differing} pixels differ from the background)" >&2
        status=1
    elif [ "${CAPTURE_GOLDEN:-0}" = "1" ]; then
        cp "${work}/datatypes.png" "${dt_golden}"
        echo "a1200-addons-smoke: captured ${dt_golden}"
    elif [ ! -f "${dt_golden}" ]; then
        echo "a1200-addons-smoke: datatypes: missing golden ${dt_golden}" >&2
        status=1
    else
        dt_metric="$(compare -metric AE "${work}/datatypes.png" "${dt_golden}" null: 2>&1 || true)"
        if [ "${dt_metric%% *}" != "0" ]; then
            echo "a1200-addons-smoke: datatypes: the capture differs from its golden (AE=${dt_metric})" >&2
            status=1
        fi
    fi
fi
if [ "$(head -c 4 "${hd}/pub.cscr" 2>/dev/null)" != "CSCR" ]; then
    echo "a1200-addons-smoke: pubscreen-wb: pub.cscr is not a CSCR capture" >&2
    status=1
fi
if [ ! -f "${hd}/done.txt" ]; then
    echo "a1200-addons-smoke: missing done.txt (a probe crashed or hung)" >&2
    tail -20 "${work}/fs-uae.log" >&2 || true
    status=1
fi
if [ "${status}" -ne 0 ]; then
    exit 1
fi

echo "a1200-addons-smoke: OK (${expected_dt}; ${expected_net}; ${expected_guide}; ${#PROBES[@]} probes; the interrupt chain)"
