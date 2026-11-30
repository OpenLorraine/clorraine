#!/usr/bin/env bash
# A500/Kickstart 1.3 Intuition GUI smoke.
#
# Decrypts the user's licensed Amiga Forever Kickstart 1.3 ROM locally (the
# decrypted image stays in gitignored build/ and is removed on exit), boots the
# GUI demo from a clean ADF under FS-UAE configured as an A500, drives it with
# the host keyboard on a private Xvfb display inside the SDK image, and compares
# the app's native screen capture to the committed golden. No emulator window is
# shown on the user's desktop; that artifact comes from the Amiga bitmap.
#
# The menus and the mouse pointer are not in the bitmap: Intuition shows the
# pointer as a hardware sprite and lays the menus out at run time. After the
# About leg the gate therefore also crops three host-window captures and
# compares them with committed goldens: the arrow pointer homed to the
# screen's top-left, and the File and Help menus held open with the right
# mouse button. The pointer is driven with host mouse motion under FS-UAE's
# input grab (Intuition's Amiga+cursor keys did not move it on this setup).
# Each crop is retaken until two in a row match. `CAPTURE_GOLDEN=1` writes the
# three crop goldens instead of comparing them.
#
# The app writes `DF0:gui.cscr` before the event loop, one `DF0:gui-*`
# handshake file per transition, and `DF0:gui.txt` after a clean Quit. The raw
# ADF is polled for those names because the emulated floppy is shared with the
# host as a normal file. FS-UAE turbo floppy mode keeps the 61 KB capture from
# stalling the event loop.
#
# Usage:
#   scripts/a500-gui-smoke.sh [binary]
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
docker_dir="$(dirname "${script_dir}")"
repo_dir="$(dirname "${docker_dir}")"
cd "${repo_dir}"

binary="${1:-build/clorraine/gui/hosted-amiga-13/gui}"
golden="${repo_dir}/docs/amiga-sdk/a500-gui.png"
pointer_golden="${repo_dir}/docs/amiga-sdk/a500-gui-pointer.png"
menu_file_golden="${repo_dir}/docs/amiga-sdk/a500-gui-menu-file.png"
menu_help_golden="${repo_dir}/docs/amiga-sdk/a500-gui-menu-help.png"
capture_golden="${CAPTURE_GOLDEN:-0}"
work="${repo_dir}/build/amiga-sdk/gui-smoke"
work_rel="${work#"${repo_dir}/"}"
adf="${work_rel}/a500-gui.adf"
rom="${work_rel}/ks13.rom"
container="clorraine-a500-gui-$$"
expected="gui: ok win 1 gad 2 menu 2 str 3 req 2"

if [ ! -f "${binary}" ]; then
    echo "a500-gui-smoke: missing binary: ${binary}" >&2
    echo "a500-gui-smoke: build it with --profile hosted-amiga-13 first" >&2
    exit 2
fi
if [ ! -f "${golden}" ]; then
    echo "a500-gui-smoke: missing golden frame: ${golden}" >&2
    exit 2
fi
if [ "${capture_golden}" != "1" ]; then
    for crop_golden in "${pointer_golden}" "${menu_file_golden}" "${menu_help_golden}"; do
        if [ ! -f "${crop_golden}" ]; then
            echo "a500-gui-smoke: missing crop golden: ${crop_golden}" >&2
            echo "a500-gui-smoke: run with CAPTURE_GOLDEN=1 once" >&2
            exit 2
        fi
    done
fi
if [ ! -f "${docker_dir}/.env" ]; then
    echo "a500-gui-smoke: docker/.env is missing; run 'make -C docker init'" >&2
    exit 2
fi
for tool in xdotool import compare convert sha1sum python3; do
    command -v "${tool}" >/dev/null 2>&1 \
        || { echo "a500-gui-smoke: missing host tool '${tool}'" >&2; exit 2; }
done

set -a
# shellcheck disable=SC1090
. "${docker_dir}/.env"
set +a
image="${IMAGE:-clorraine-sdk:dev}"

xvfb_num=$(( ($$ % 50) + 60 ))
while [ -e "/tmp/.X11-unix/X${xvfb_num}" ]; do
    xvfb_num=$((xvfb_num + 1))
done
xvfb_display=":${xvfb_num}"
xvfb_container="clorraine-a500-gui-xvfb-$$"

cleanup() {
    docker rm -f "${container}" "${xvfb_container}" >/dev/null 2>&1 || true
    rm -f "/tmp/.X11-unix/X${xvfb_display#:}"
    rm -f "${repo_dir}/${rom}"
}
trap cleanup EXIT

rm -rf "${work:?}"/*
mkdir -p "${work}/S"
# Run Xvfb inside the SDK image so FS-UAE gets a compatible GLX context. The
# socket is shared with the host, so no host Xvfb or desktop display is needed.
docker run -d --rm --name "${xvfb_container}" \
    -v /tmp/.X11-unix:/tmp/.X11-unix \
    "${image}" Xvfb "${xvfb_display}" \
    -screen 0 1280x720x24 -ac +extension GLX -noreset >/dev/null
for _ in $(seq 1 100); do
    [ -S "/tmp/.X11-unix/X${xvfb_display#:}" ] && break
    sleep 0.1
done
if [ ! -S "/tmp/.X11-unix/X${xvfb_display#:}" ]; then
    echo "a500-gui-smoke: the private Xvfb did not start" >&2
    docker logs "${xvfb_container}" >&2 2>/dev/null || true
    exit 1
fi
export DISPLAY="${xvfb_display}"
unset XAUTHORITY

cp "${binary}" "${work}/gui"
printf 'DF0:gui\n' > "${work}/startup-sequence"
cp "${work}/startup-sequence" "${work}/S/startup-sequence"

# Decrypt the licensed Cloanto ROM locally. The official A500 Kickstart 1.3
# SHA-1 is 891e9a547772fe0c6c19b610baf8bc4ea7fcb785.
(
    cd "${docker_dir}"
    docker compose -p clorraine --env-file .env -f compose.yaml run --rm -T dev \
        python3 -c "from amitools.rom.kickrom import Loader; data = Loader.load('/amiga/roms/amiga-os-130.rom', '/amiga/roms/rom.key'); open('/work/${rom}', 'wb').write(data)"
)
sha1="$(sha1sum "${repo_dir}/${rom}" | awk '{print $1}')"
if [ "${sha1}" != "891e9a547772fe0c6c19b610baf8bc4ea7fcb785" ]; then
    echo "a500-gui-smoke: decrypted ROM has unexpected SHA-1 ${sha1}" >&2
    exit 1
fi

# Build a clean ADF. The bootblock executes the root startup-sequence on 1.3.
xdftool() {
    (
        cd "${docker_dir}"
        docker compose -p clorraine --env-file .env -f compose.yaml run --rm -T dev \
            xdftool "/work/${adf}" "$@"
    )
}
xdftool create + format CNEXT >/dev/null
xdftool write "/work/${work_rel}/gui" gui + protect gui +re >/dev/null
xdftool write "/work/${work_rel}/startup-sequence" startup-sequence >/dev/null
xdftool makedir S + write "/work/${work_rel}/S/startup-sequence" S/startup-sequence >/dev/null
xdftool boot install boot1x >/dev/null
if ! xdftool list | grep -q ' startup-sequence'; then
    echo "a500-gui-smoke: the ADF has no root startup-sequence" >&2
    exit 1
fi

# The private Xvfb display shows no window on the user's desktop. The 640x512
# window with the 640x512 zoom shows the screen's top-left at (0,0), each
# lowres pixel as 2x2 host pixels, so the menu bar and the pointer are inside
# the window. The input grab lets host mouse motion drive the Amiga pointer.
# The app's own capture is unaffected by the window.
docker run --rm --name "${container}" \
    -e DISPLAY="${xvfb_display}" \
    -e SDL_VIDEO_X11_XINPUT2=0 \
    -v "${repo_dir}":/work \
    -v "${AMIGA_DATA}":/amiga:ro \
    -v /tmp/.X11-unix:/tmp/.X11-unix \
    "${image}" fs-uae \
    --amiga-model=A500 \
    --kickstart-file="/work/${rom}" \
    --floppy-drive-0="/work/${adf}" \
    --writable-floppy-images=1 \
    --window-width=640 --window-height=512 \
    --window-border=0 \
    --zoom=640x512 \
    --initial-input-grab=1 \
    --floppy-drive-speed=0 \
    > "${work}/fs-uae.log" 2>&1 &
runner=$!

window=""
for _ in $(seq 1 90); do
    window="$(xdotool search --name 'FS-UAE' 2>/dev/null | tail -1 || true)"
    [ -n "${window}" ] && break
    sleep 1
done
if [ -z "${window}" ]; then
    echo "a500-gui-smoke: no FS-UAE window" >&2
    tail -20 "${work}/fs-uae.log" >&2 || true
    exit 1
fi

focus() {
    window="$(xdotool search --name 'FS-UAE' 2>/dev/null | tail -1 || true)"
    if [ -n "${window}" ]; then
        xdotool windowfocus --sync "${window}" || true
        xdotool mousemove --window "${window}" 10 10 || true
    fi
    sleep 0.3
}

press() {
    local modifier="$1"
    local key="$2"
    focus
    if [ -n "${modifier}" ]; then
        xdotool keydown "${modifier}"
    fi
    xdotool key "${key}"
    if [ -n "${modifier}" ]; then
        xdotool keyup "${modifier}"
    fi
}

# The demo writes one handshake file per transition. Polling the raw ADF is
# the only reliable clock here: the emulated floppy and the requester
# transitions can take several seconds, so fixed sleeps race the UI.
wait_state() {
    local name="$1"
    for _ in $(seq 1 90); do
        if grep -aq "gui-${name}" "${repo_dir}/${adf}" 2>/dev/null; then
            return 0
        fi
        sleep 1
    done
    return 1
}

# Wait for the UI, the native capture, and the event loop.
if ! wait_state "ready"; then
    echo "a500-gui-smoke: the demo never became ready" >&2
    tail -20 "${work}/fs-uae.log" >&2 || true
    exit 1
fi

# Type into the active string gadget, end the edit with Return, then use the
# Amiga-key shortcuts. Left Amiga is Super_L; Right Amiga is Menu on this host
# mapping. Each shortcut is retried until the demo writes the next handshake.
focus
xdotool key --delay 150 a b c
sleep 1
press "" "Return"

for _ in $(seq 1 20); do
    press "Super_L" "v"
    sleep 1
    grep -aq "gui-answered" "${repo_dir}/${adf}" 2>/dev/null && break
done
if ! grep -aq "gui-answered" "${repo_dir}/${adf}" 2>/dev/null; then
    echo "a500-gui-smoke: the Continue requester was not answered" >&2
    xdftool list >&2 || true
    exit 1
fi

for _ in $(seq 1 8); do
    press "Menu" "h"
    sleep 1
    grep -aq "gui-hello" "${repo_dir}/${adf}" 2>/dev/null && break
done
if ! grep -aq "gui-hello" "${repo_dir}/${adf}" 2>/dev/null; then
    echo "a500-gui-smoke: the Hello menu item was not selected" >&2
    xdftool list >&2 || true
    exit 1
fi

press "Menu" "a"
sleep 1
press "Menu" "a"
for _ in $(seq 1 20); do
    press "Super_L" "v"
    sleep 1
    grep -aq "gui-about" "${repo_dir}/${adf}" 2>/dev/null && break
done
if ! grep -aq "gui-about" "${repo_dir}/${adf}" 2>/dev/null; then
    echo "a500-gui-smoke: the About requester was not answered" >&2
    xdftool list >&2 || true
    exit 1
fi

# Host-window crops of the pointer and the two menus. Screen pixel (x, y) is
# host pixel (2x, 2y). A relative host motion of 16 units moves the Amiga
# pointer 4 screen pixels, so the moves below are in steps of 16, one per
# frame or more. From homing to the last crop nothing else moves the pointer.
window_shot="${work}/window.png"
# Capture the FS-UAE window and crop `<w>x<h>+<x>+<y>` to `$2`; retake until
# two crops in a row match, at most ten times.
stable_crop() {
    local geometry="$1" out="$2" previous="${work}/previous-crop.png" size metric tries
    rm -f "${previous}" "${out}"
    for tries in $(seq 1 10); do
        sleep 0.5
        window="$(xdotool search --name 'FS-UAE' 2>/dev/null | tail -1 || true)"
        if ! import -window "${window}" "${window_shot}" 2>/dev/null; then
            continue
        fi
        size="$(identify -format '%wx%h' "${window_shot}" 2>/dev/null || true)"
        if [ "${size}" != "640x512" ]; then
            echo "a500-gui-smoke: unexpected FS-UAE window size: ${size:-unknown} (pinned 640x512)" >&2
            exit 1
        fi
        convert "${window_shot}" -crop "${geometry}" +repage "${out}"
        if [ -f "${previous}" ]; then
            metric="$(compare -metric AE "${out}" "${previous}" null: 2>&1 || true)"
            if [ "${metric%% *}" = "0" ]; then
                return 0
            fi
        fi
        cp "${out}" "${previous}"
    done
    echo "a500-gui-smoke: the crop ${geometry} never settled in ${tries} tries" >&2
    exit 1
}
# Relative pointer motion in steps of 16 units.
move_right() {
    local steps="$1"
    for _ in $(seq 1 "${steps}"); do
        xdotool mousemove_relative -- 16 0
        sleep 0.1
    done
}
window="$(xdotool search --name 'FS-UAE' 2>/dev/null | tail -1 || true)"
xdotool windowfocus --sync "${window}" || true
sleep 0.5
# Home the pointer: it clamps at the screen's top-left. The arrow's hot spot
# is its top-left pixel, so the image starts at (0, 0).
for _ in $(seq 1 12); do
    xdotool mousemove_relative -- -200 -200
    sleep 0.1
done
# The pointer crop covers 16 x 20 screen pixels: the 16 image rows and four
# rows below, which must show nothing of the pointer.
stable_crop 32x40+0+0 "${work}/pointer.png"
# Hold the right button and move to x 16 (inside File), then to x 64 (inside
# Help). Each menu crop covers 160 x 50 screen pixels from the top-left.
xdotool mousedown 3
sleep 0.5
move_right 4
stable_crop 320x100+0+0 "${work}/menu-file.png"
move_right 12
stable_crop 320x100+0+0 "${work}/menu-help.png"
# Release over the bar, where no item is highlighted; the demo ignores the
# empty menu event that produces.
xdotool mouseup 3
sleep 1

for _ in $(seq 1 8); do
    press "Menu" "q"
    sleep 1
    grep -aq "gui-quit" "${repo_dir}/${adf}" 2>/dev/null && break
done
if ! grep -aq "gui-quit" "${repo_dir}/${adf}" 2>/dev/null; then
    echo "a500-gui-smoke: the Quit menu item was not selected" >&2
    xdftool list >&2 || true
    exit 1
fi

# The report file is created before its data is committed, so poll the data
# itself. The literal in the program is `gui: ok win ` with a NUL after `win`,
# which does not match the `win 1` that only the report line contains.
reported=0
for _ in $(seq 1 60); do
    if grep -aq "gui: ok win 1" "${repo_dir}/${adf}" 2>/dev/null; then
        reported=1
        break
    fi
    sleep 1
done
if [ "${reported}" -ne 1 ]; then
    echo "a500-gui-smoke: the demo never wrote the report line" >&2
    echo "a500-gui-smoke: last ADF listing:" >&2
    xdftool list >&2 || true
    exit 1
fi

# The report's data block reaches the ADF before AmigaDOS writes the file's
# header block, which waits in the floppy track buffer until the drive goes
# idle. Stopping the emulator earlier leaves a file xdftool cannot read, so
# wait until the image has stopped changing for three seconds.
last_sum=""
stable=0
for _ in $(seq 1 30); do
    sum="$(sha1sum "${repo_dir}/${adf}" | awk '{print $1}')"
    if [ "${sum}" = "${last_sum}" ]; then
        stable=$((stable + 1))
        [ "${stable}" -ge 3 ] && break
    else
        stable=0
        last_sum="${sum}"
    fi
    sleep 1
done

docker stop -t 5 "${container}" >/dev/null 2>&1 || true
wait "${runner}" 2>/dev/null || true

xdftool read gui.cscr "/work/${work_rel}/gui.cscr" >/dev/null
xdftool read gui.txt "/work/${work_rel}/gui.txt" >/dev/null
python3 "${script_dir}/cscr2png.py" "${work}/gui.cscr" "${work}/gui.png" --scale 2

actual="$(cat "${work}/gui.txt")"
if [ "${actual}" != "${expected}" ]; then
    echo "a500-gui-smoke: report line mismatch" >&2
    echo "  expected: ${expected}" >&2
    echo "  actual:   ${actual}" >&2
    exit 1
fi

metric="$(compare -metric AE "${work}/gui.png" "${golden}" null: 2>&1 || true)"
metric="${metric%% *}"
if [ "${metric}" != "0" ]; then
    echo "a500-gui-smoke: native frame mismatch (${metric} pixels differ)" >&2
    echo "a500-gui-smoke: captured frame kept at ${work}/gui.png" >&2
    exit 1
fi

if [ "${capture_golden}" = "1" ]; then
    cp "${work}/pointer.png" "${pointer_golden}"
    cp "${work}/menu-file.png" "${menu_file_golden}"
    cp "${work}/menu-help.png" "${menu_help_golden}"
    echo "a500-gui-smoke: captured ${pointer_golden}, ${menu_file_golden}, and ${menu_help_golden}"
else
    for pair in "pointer.png:${pointer_golden}" "menu-file.png:${menu_file_golden}" \
                "menu-help.png:${menu_help_golden}"; do
        crop="${work}/${pair%%:*}"
        crop_golden="${pair#*:}"
        metric="$(compare -metric AE "${crop}" "${crop_golden}" null: 2>&1 || true)"
        metric="${metric%% *}"
        if [ "${metric}" != "0" ]; then
            echo "a500-gui-smoke: ${pair%%:*} differs from its golden (${metric} pixels); kept at ${crop}" >&2
            exit 1
        fi
    done
fi

echo "a500-gui-smoke: OK (frame: ${golden}; pointer and menu crops; line: ${actual})"
