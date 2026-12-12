#!/usr/bin/env bash
# A500/Kickstart 1.3 fault-cleanup gate.
#
# Boots a copy of the licensed Workbench 1.3.5 HDF on a real A500/KS1.3 and
# runs the fault-cleanup probes from its startup-sequence. Each probe acquires
# OS resources (an interrupt server, a public port, a custom display, a screen
# with a window and a console, a disk font, or a layer, copper list, sprites,
# an audio channel, and a sample) and then faults, or returns normally without
# releasing them. Two probes fault inside a worker task, which the parent
# reports. Three more block in a wait; the gate presses Ctrl-C once in the
# emulator window with xdotool, a few seconds after the go-marker the
# startup-sequence writes for that probe. A missed press fails the case: the
# probe runs to its end or never returns, and the end marker never appears.
# A test-only walker records the system state, including the Shell's current
# directory, before and after every probe; the runtime must leave it exactly
# as it found it, and each probe must print its expected output and leave
# with its expected rc. Every case starts in SYS:S, below the volume's root,
# so no probe inherits a directory an earlier one left and a restore that
# leaves the Shell at the root changes the walker's line; the walker also
# prints the directory lock's identity. Three probes change their directory
# and return, fault, or are broken.
#
# The interrupt case runs the interrupt probe under the test-only chain
# fixture, whose own servers sit below the probe's on the VBlank and ports
# chains. The fixture runs the probe synchronously and counts its own calls
# while the probe's servers are present; the probe's servers must leave every
# interrupt unclaimed, so the counts must match (irq-chain-check.sh).
#
# FS-UAE keeps the HDF locked while it runs, so every walker line, every
# probe's output, and every rc marker is redirected to a blank capture ADF in
# DF1. DF0 stays empty so Kickstart 1.3 boots the HDF. The host polls the raw
# ADF for the end marker while the emulator runs and unpacks the files after
# it stops. Runs on a private Xvfb display; no window opens on the desktop.
#
# The DMA-control probe toggles copper DMA through `setDma` and reads the
# result back from DMACONR; its own writes name only the copper DMA bit, and
# it restores that bit before it prints, so a mismatch cannot disturb the
# later cases.
#
# The screen-text crash-safety probe saves its screen to DF1:, and the gate
# compares each text copy clipped at a screen edge with the same part of a
# reference copy drawn fully inside the screen. The last case reads the
# capture disk's bootblock with trackdisk into memory outside chip RAM; the
# A500 is pinned to 512 KB of slow RAM, and a crash there loses no other
# case's evidence.
#
# Usage:
#   docker/scripts/a500-fault-cleanup-smoke.sh
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
docker_dir="$(dirname "${script_dir}")"
repo_dir="$(dirname "${docker_dir}")"
cd "${repo_dir}"

work="${repo_dir}/build/amiga-sdk/a500-fault-cleanup"
work_rel="${work#"${repo_dir}/"}"
hdf_rel="${work_rel}/workbench.hdf"
adf_rel="${work_rel}/capture.adf"
rom_rel="${work_rel}/ks13.rom"
container="clorraine-a500-fault-cleanup-$$"
done_marker="fault-cleanup-done"

# Each entry is `<probe>|<expected output>|<rc>|<memory>[|break]`. The
# expected output is the probe's whole output, with `\n` between lines. The rc
# is `fail` when the probe must leave with a failing return code (20, after a
# fault or a break) and `ok` when it must return normally. The memory column
# is `chip` for the probes whose free chip and total memory must also come
# back exactly: device-fault, which loads only ROM-resident code, text-clip,
# which must free the temporary raster its clipped text uses, and
# sprite-close, which drops a screen before the sprite shown on it; every
# other probe uses `-`.
# A trailing `break` makes the gate press Ctrl-C once while the probe waits.
# A trailing `irq` runs the probe under the interrupt-chain fixture; its
# output is checked against the fixture's counts instead of a literal line.
CASES=(
    "display-fault|error E11211: index out of range|fail|-"
    "window-fault|error E11211: index out of range|fail|-"
    "font-fault|error E11211: index out of range|fail|-"
    "device-fault|error E11211: index out of range|fail|chip"
    "handler-fault|error E11211: index out of range|fail|-"
    "irq-handler-fault|waiting\nerror E11211: index out of range|fail|-"
    "clean-exit|clean|ok|-"
    "worker-fault|error E11210: integer division by zero|fail|-"
    "worker-fault-unjoined|error E11211: index out of range\nerror E11210: integer division by zero|fail|-"
    "break-timer|waiting\n***Break|fail|-|break"
    "break-own-mask|waiting\nbreak bit|ok|-|break"
    "irq-probe|-|ok|-|irq"
    "blit-race|blitrace: ok last true same true move true size true new true free true|ok|-"
    "sprite-close|spriteclose: ok|ok|chip"
    "menu-limits|menulimits: ok menus 8 long false|ok|-"
    "cd-twice|cdtwice: ok a true b true|ok|-"
    "cd-fault|error E11210: integer division by zero|fail|-"
    "cd-break|waiting\n***Break|fail|-|break"
    "text-clip|textclip: ok w 32 h 8|ok|chip"
    "text-width|textwidth: ok topaz 40000 320000 diamond true true|ok|-"
    "dma-control|dmacontrol: ok|ok|-"
    "chip-io|chipio: ok dos 1 buf 1|ok|-"
)

# The source of a probe: the protocol probes, the fault-cleanup probes, and
# the two crash-safety probes this gate runs.
probe_source() {
    if [ -f "examples/robustness/protocol/$1.clo" ]; then
        printf 'examples/robustness/protocol/%s.clo' "$1"
        return
    fi
    case "$1" in
        text-clip | text-width) printf 'examples/robustness/crash-safety/%s.clo' "$1" ;;
        *) printf 'examples/robustness/fault-cleanup/%s.clo' "$1" ;;
    esac
}

# The text-clip copies as `<x> <y>`; the reference copy is at (140, 100). The
# text is 32x8 pixels. Each window spans the copy's columns and the rows from
# one text height above to one below its baseline, cut to the 320x200 screen,
# and must equal the same-size window shifted by the copy's offset from the
# reference. The copies at y 2 and 3 lie in the screen's title-bar rows, which
# the probe's clear covers; it opens no window, so nothing redraws the bar.
TEXT_REF_X=140
TEXT_REF_Y=100
TEXT_W=32
TEXT_H=8
TEXT_COPIES=("-13 50" "300 70" "140 2" "140 202" "-20 3" "305 203")

if [ ! -x "${repo_dir}/target/debug/clc" ]; then
    echo "a500-fault-cleanup-smoke: compiler not found; run make sdk-a500-fault-cleanup" >&2
    exit 2
fi
if [ ! -f "${docker_dir}/.env" ]; then
    echo "a500-fault-cleanup-smoke: docker/.env is missing; run 'make -C docker init'" >&2
    exit 2
fi
set -a
# shellcheck disable=SC1090
. "${docker_dir}/.env"
set +a
image="${IMAGE:-clorraine-sdk:dev}"
if [ -z "${AMIGA_DATA:-}" ]; then
    echo "a500-fault-cleanup-smoke: AMIGA_DATA is not set in docker/.env" >&2
    exit 2
fi
if [ ! -f "${AMIGA_DATA}/hdf/workbench-135.hdf" ]; then
    echo "a500-fault-cleanup-smoke: missing Workbench 1.3.5 HDF under ${AMIGA_DATA}/hdf" >&2
    exit 2
fi
# shellcheck disable=SC1091
. "${script_dir}/irq-chain-check.sh"
for tool in sha1sum xdotool python3 convert compare identify; do
    command -v "${tool}" >/dev/null 2>&1 \
        || { echo "a500-fault-cleanup-smoke: missing host tool '${tool}'" >&2; exit 2; }
done

xvfb_num=$(( ($$ % 50) + 60 ))
while [ -e "/tmp/.X11-unix/X${xvfb_num}" ]; do
    xvfb_num=$((xvfb_num + 1))
done
xvfb_display=":${xvfb_num}"
xvfb_container="clorraine-$(basename "${BASH_SOURCE[0]}" .sh)-xvfb-$$"

cleanup() {
    docker rm -f "${container}" "${xvfb_container}" >/dev/null 2>&1 || true
    rm -f "/tmp/.X11-unix/X${xvfb_display#:}"
    rm -f "${repo_dir}/${rom_rel}"
}
trap cleanup EXIT

# Run a command in the SDK container with the repository at /work.
sdk() {
    (
        cd "${docker_dir}"
        docker compose -p clorraine --env-file .env -f compose.yaml run --rm -T dev "$@"
    )
}

rm -rf "${work}"
mkdir -p "${work}/bin" "${work}/capture"

# Build the walker, the interrupt-chain fixture, and every probe for
# Kickstart 1.3 with the release line of the compile matrix, as the other A500
# gates do.
{
    echo "set -euo pipefail"
    echo "m68k-amigaos-gcc -std=c99 -mcrt=nix13 -m68000 -O2 -Wall -Wextra -Werror -s \\"
    echo "    -o ${work_rel}/bin/walker docker/scripts/fault-cleanup-walker.c"
    echo "m68k-amigaos-gcc -std=c99 -mcrt=nix13 -m68000 -fwrapv -O2 -Wall -Wextra -Werror -s \\"
    echo "    -o ${work_rel}/bin/irq-chain docker/scripts/irq-chain.c"
    for entry in "${CASES[@]}"; do
        name="${entry%%|*}"
        echo "./target/debug/clc --profile hosted-amiga-13 -o ${work_rel}/bin/${name}.c \\"
        echo "    $(probe_source "${name}")"
        echo "m68k-amigaos-gcc -std=c99 -mcrt=nix13 -m68000 -fwrapv -O2 -ffunction-sections \\"
        echo "    -fdata-sections -Wl,--gc-sections -s -o ${work_rel}/bin/${name} \\"
        echo "    ${work_rel}/bin/${name}.c -lamiga -lm"
    done
} > "${work}/build.sh"
sdk bash "/work/${work_rel}/build.sh"

# The startup-sequence brackets every probe with the walker. FailAt 100 keeps
# the script running after a probe's failing rc; IF FAIL records it.
{
    echo "FailAt 100"
    echo "Assign FONTS: SYS:Fonts"
    index=0
    for entry in "${CASES[@]}"; do
        index=$((index + 1))
        id="$(printf '%02d' "${index}")"
        name="${entry%%|*}"
        echo "CD SYS:S"
        echo "SYS:fc/walker >DF1:${id}.wb before"
        if [ "${entry##*|}" = "break" ]; then
            # One unredirected line makes this Shell the console's last
            # user, so the console's Ctrl-C reaches the probe it runs. The
            # marker tells the host the probe is about to start.
            echo "Echo \"fault cleanup: Ctrl-C probe ${id}\""
            echo "Echo >DF1:${id}.go \"break-go-${id}\""
        fi
        if [ "${entry##*|}" = "irq" ]; then
            # AmigaDOS 1.x takes a redirection only right after the command
            # name; the quoted argument is the command the fixture runs.
            # IF FAIL below sees the fixture's rc; the probe's own result is
            # its output line, which the fixture's counts are checked against.
            echo "SYS:fc/irq-chain >DF1:${id}.irq \"SYS:fc/${name} >DF1:${id}.out\""
        else
            echo "SYS:fc/${name} >DF1:${id}.out"
        fi
        echo "IF FAIL"
        echo "  Echo >DF1:${id}.rc \"rc fail\""
        echo "EndIF"
        echo "SYS:fc/walker >DF1:${id}.wa after"
    done
    echo "Echo >DF1:done \"${done_marker}\""
} > "${work}/startup-sequence"

cp "${AMIGA_DATA}/hdf/workbench-135.hdf" "${repo_dir}/${hdf_rel}"
chmod u+w "${repo_dir}/${hdf_rel}"
# The Workbench 1.3.5 volume is nearly full. Six applications no probe uses
# are deleted from this disposable copy to make room for the probes.
hdf_commands=(delete AmigaBASIC + delete PCUtil/PCCopy + delete PCUtil/PCFormat
    + delete Tools/MEmacs + delete Tools/IconEd + delete Utilities/Notepad +)
hdf_commands+=(makedir fc + write "/work/${work_rel}/bin/walker" fc/walker + protect fc/walker +re)
hdf_commands+=(+ write "/work/${work_rel}/bin/irq-chain" fc/irq-chain + protect fc/irq-chain +re)
for entry in "${CASES[@]}"; do
    name="${entry%%|*}"
    hdf_commands+=(+ write "/work/${work_rel}/bin/${name}" "fc/${name}" + protect "fc/${name}" +re)
done
hdf_commands+=(+ delete S/startup-sequence + write "/work/${work_rel}/startup-sequence" S/startup-sequence)
sdk xdftool "/work/${hdf_rel}" "${hdf_commands[@]}" >/dev/null

# A blank, unbootable capture disk for DF1.
sdk xdftool "/work/${adf_rel}" create + format Capture >/dev/null

sdk python3 -c "from amitools.rom.kickrom import Loader; data = Loader.load('/amiga/roms/amiga-os-130.rom', '/amiga/roms/rom.key'); open('/work/${rom_rel}', 'wb').write(data)"
sha1="$(sha1sum "${repo_dir}/${rom_rel}" | awk '{print $1}')"
if [ "${sha1}" != "891e9a547772fe0c6c19b610baf8bc4ea7fcb785" ]; then
    echo "a500-fault-cleanup-smoke: decrypted ROM has unexpected SHA-1 ${sha1}" >&2
    exit 1
fi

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
    echo "a500-fault-cleanup-smoke: the private Xvfb did not start" >&2
    docker logs "${xvfb_container}" >&2 2>/dev/null || true
    exit 1
fi
export DISPLAY="${xvfb_display}"
unset XAUTHORITY

docker run --rm --name "${container}" \
    -e DISPLAY="${xvfb_display}" \
    -e SDL_VIDEO_X11_XINPUT2=0 \
    -v "${repo_dir}":/work \
    -v "${AMIGA_DATA}":/amiga:ro \
    -v /tmp/.X11-unix:/tmp/.X11-unix \
    "${image}" fs-uae \
    --amiga-model=A500 \
    --slow-memory=512 \
    --kickstart-file="/work/${rom_rel}" \
    --hard-drive-0="/work/${hdf_rel}" \
    --hard-drive-0-label=DH0 \
    --hard-drive-0-priority=0 \
    --floppy-drive-count=2 \
    --floppy-drive-1="/work/${adf_rel}" \
    --writable-floppy-images=1 \
    --floppy-drive-speed=0 \
    --window-width=640 --window-height=256 --window-border=0 \
    --scale-x=1 --scale-y=1 --crop=1 \
    > "${work}/fs-uae.log" 2>&1 &
runner=$!

# Press Ctrl-C once for each break probe, a few seconds after its marker
# appears, so the probe has reached its wait. A second press could reach the
# next command, so there is no retry; a missed break fails that case.
index=0
for entry in "${CASES[@]}"; do
    index=$((index + 1))
    [ "${entry##*|}" = "break" ] || continue
    id="$(printf '%02d' "${index}")"
    seen=0
    for _ in $(seq 1 300); do
        if grep -aq "break-go-${id}" "${repo_dir}/${adf_rel}" 2>/dev/null; then
            seen=1
            break
        fi
        sleep 1
    done
    if [ "${seen}" -ne 1 ]; then
        echo "a500-fault-cleanup-smoke: ${entry%%|*}: the probe never started" >&2
        break
    fi
    sleep 4
    window="$(xdotool search --name 'FS-UAE' 2>/dev/null | tail -1 || true)"
    if [ -n "${window}" ]; then
        xdotool windowfocus --sync "${window}" || true
        xdotool mousemove --window "${window}" 10 10 || true
        sleep 0.3
    fi
    xdotool key ctrl+c
done

# The A500 reaches the Shell in roughly forty seconds; each probe and its two
# walker runs take a few seconds more. The marker is the last line of the
# startup-sequence, so its data on the capture disk means every probe ran.
finished=0
for _ in $(seq 1 300); do
    if grep -aq "${done_marker}" "${repo_dir}/${adf_rel}" 2>/dev/null; then
        finished=1
        break
    fi
    sleep 1
done
# The marker's data block reaches the ADF before AmigaDOS writes the last
# header blocks, which wait in the floppy track buffer until the drive goes
# idle, so stop only once the image has been unchanged for three seconds.
last_sum=""
stable=0
for _ in $(seq 1 30); do
    sum="$(sha1sum "${repo_dir}/${adf_rel}" | awk '{print $1}')"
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

# A machine that crashed mid-write leaves a damaged capture disk. Report it
# and go on: every case whose files are missing then fails by name.
if ! sdk xdftool "/work/${adf_rel}" unpack "/work/${work_rel}/capture" \
        > "${work}/unpack.log" 2>&1; then
    echo "a500-fault-cleanup-smoke: the capture disk is damaged: $(tail -1 "${work}/unpack.log")" >&2
fi
capture="${work}/capture/Capture"
[ -d "${capture}" ] || capture="${work}/capture"

# The text of one capture file without Amiga line ends, or empty.
captured() {
    if [ -f "${capture}/$1" ]; then
        tr -d '\r' < "${capture}/$1"
    fi
}

status=0
index=0
for entry in "${CASES[@]}"; do
    index=$((index + 1))
    id="$(printf '%02d' "${index}")"
    IFS='|' read -r name want_raw want_rc want_chip kind <<< "${entry}"
    want_output="$(printf '%b' "${want_raw}")"
    before="$(captured "${id}.wb")"
    output="$(captured "${id}.out")"
    rc_line="$(captured "${id}.rc")"
    after="$(captured "${id}.wa")"
    # The chip-io case proves the chip copy only when the machine has memory
    # outside chip RAM for the heap to land in: the walker's total free memory
    # must exceed its free chip memory by more than 256 KB (the 512 KB of slow
    # RAM, minus what the system keeps there; without slow RAM the two are
    # nearly equal).
    if [ "${name}" = "chip-io" ]; then
        read -r chip_free mem_free <<< "$(sed -n 's/.* chip \([0-9]*\) mem \([0-9]*\)$/\1 \2/p' <<< "${before}")"
        if [ -z "${chip_free}" ] || [ $(( mem_free - chip_free )) -le 262144 ]; then
            echo "a500-fault-cleanup-smoke: chip-io: no slow RAM outside chip memory (${before})" >&2
            status=1
        fi
    fi
    # The memory fields come last; keep them only where they are asserted.
    if [ "${want_chip}" != "chip" ]; then
        before="${before% chip *}"
        after="${after% chip *}"
    fi

    case_ok=1
    if [ -z "${before}" ] || [ -z "${after}" ]; then
        echo "a500-fault-cleanup-smoke: ${name}: missing walker line (before '${before}', after '${after}')" >&2
        case_ok=0
    elif [ "${before#before }" != "${after#after }" ]; then
        echo "a500-fault-cleanup-smoke: ${name}: system state changed" >&2
        echo "  ${before}" >&2
        echo "  ${after}" >&2
        case_ok=0
    fi
    if [ "${kind}" = "irq" ]; then
        if ! irq_chain_check "a500-fault-cleanup-smoke: ${name}" "${output}" "$(captured "${id}.irq")"; then
            case_ok=0
        fi
    elif [ "${output}" != "${want_output}" ]; then
        echo "a500-fault-cleanup-smoke: ${name}: output mismatch" >&2
        echo "  expected: ${want_output}" >&2
        echo "  actual:   ${output}" >&2
        case_ok=0
    fi
    if [ "${want_rc}" = "fail" ] && [ "${rc_line}" != "rc fail" ]; then
        echo "a500-fault-cleanup-smoke: ${name}: expected a failing rc" >&2
        case_ok=0
    elif [ "${want_rc}" = "ok" ] && [ -n "${rc_line}" ]; then
        echo "a500-fault-cleanup-smoke: ${name}: unexpected failing rc" >&2
        case_ok=0
    fi
    if [ "${case_ok}" -eq 1 ]; then
        echo "a500-fault-cleanup-smoke: ${name}: ok (${after#after })"
    else
        status=1
    fi
done

# Compare each clipped text copy with the reference. A crop is a window
# `<w>x<h>+<x>+<y>` of the converted capture; AE counts differing pixels.
text_window() {
    local png="$1" geometry="$2" out="$3"
    rm -f "${out}"
    convert "${png}" -crop "${geometry}" +repage "${out}" 2>/dev/null || true
}
if [ -f "${capture}/text.cscr" ]; then
    text_png="${work}/text.png"
    text_ok=1
    if ! python3 "${script_dir}/cscr2png.py" "${capture}/text.cscr" "${text_png}" >/dev/null; then
        echo "a500-fault-cleanup-smoke: text-clip: the capture does not convert" >&2
        text_ok=0
    else
        ref_geometry="${TEXT_W}x$((2 * TEXT_H))+${TEXT_REF_X}+$((TEXT_REF_Y - TEXT_H))"
        text_window "${text_png}" "${ref_geometry}" "${work}/text-ref.png"
        colours="$(identify -format '%k' "${work}/text-ref.png" 2>/dev/null || echo 0)"
        if [ "${colours}" -lt 2 ] 2>/dev/null; then
            echo "a500-fault-cleanup-smoke: text-clip: the reference text is missing" >&2
            text_ok=0
        fi
        for copy in "${TEXT_COPIES[@]}"; do
            read -r cx cy <<< "${copy}"
            x0=$(( cx > 0 ? cx : 0 ))
            x1=$(( cx + TEXT_W < 320 ? cx + TEXT_W : 320 ))
            y0=$(( cy - TEXT_H > 0 ? cy - TEXT_H : 0 ))
            y1=$(( cy + TEXT_H < 200 ? cy + TEXT_H : 200 ))
            w=$(( x1 - x0 ))
            h=$(( y1 - y0 ))
            dx=$(( TEXT_REF_X - cx ))
            dy=$(( TEXT_REF_Y - cy ))
            text_window "${text_png}" "${w}x${h}+${x0}+${y0}" "${work}/text-copy.png"
            text_window "${text_png}" "${w}x${h}+$(( x0 + dx ))+$(( y0 + dy ))" "${work}/text-want.png"
            diff_pixels="$(compare -metric AE "${work}/text-copy.png" "${work}/text-want.png" null: 2>&1 || true)"
            diff_pixels="${diff_pixels%% *}"
            if [ "${diff_pixels}" != "0" ]; then
                echo "a500-fault-cleanup-smoke: text-clip: the copy at (${cx}, ${cy}) differs from the reference in ${diff_pixels} pixels" >&2
                text_ok=0
            fi
        done
        # Everything outside the reference and copy windows is background:
        # text drawn far outside the screen, or wrapped across a row end by
        # an unclipped draw, would leave pixels there.
        rest_args=()
        for copy in "${TEXT_REF_X} ${TEXT_REF_Y}" "${TEXT_COPIES[@]}"; do
            read -r cx cy <<< "${copy}"
            rest_args+=(-draw "rectangle $(( cx > 0 ? cx : 0 )),$(( cy - TEXT_H > 0 ? cy - TEXT_H : 0 )) $(( cx + TEXT_W < 320 ? cx + TEXT_W - 1 : 319 )),$(( cy + TEXT_H < 200 ? cy + TEXT_H - 1 : 199 ))")
        done
        rm -f "${work}/text-rest.png"
        background="$(convert "${text_png}" -format '%[pixel:p{0,199}]' info: 2>/dev/null || true)"
        convert "${text_png}" -fill "${background}" "${rest_args[@]}" "${work}/text-rest.png" 2>/dev/null || true
        rest_colours="$(identify -format '%k' "${work}/text-rest.png" 2>/dev/null || echo 0)"
        if [ "${rest_colours}" != "1" ]; then
            echo "a500-fault-cleanup-smoke: text-clip: pixels outside the text windows changed (${rest_colours} colours)" >&2
            text_ok=0
        fi
        if [ "${text_ok}" -eq 1 ]; then
            echo "a500-fault-cleanup-smoke: text-clip: ${#TEXT_COPIES[@]} clipped copies match the reference"
        fi
    fi
    [ "${text_ok}" -eq 1 ] || status=1
else
    echo "a500-fault-cleanup-smoke: text-clip: missing text.cscr" >&2
    status=1
fi

if [ "${finished}" -ne 1 ]; then
    echo "a500-fault-cleanup-smoke: the startup-sequence never finished (timeout or crash)" >&2
    tail -20 "${work}/fs-uae.log" >&2 || true
    status=1
fi
if [ "${status}" -ne 0 ]; then
    echo "a500-fault-cleanup-smoke: FAILED" >&2
    exit 1
fi
echo "a500-fault-cleanup-smoke: OK"
