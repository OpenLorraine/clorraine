# Shared check for the interrupt-chain fixture's output; sourced by the A500
# fault-cleanup and A1200 add-ons gates.
#
# irq_chain_check <label> <probe output> <fixture output>
#
# The probe prints `irq: ok ticks T ports N`: the calls its VBlank and ports
# handlers counted. The fixture prints `irqchain: ok vblank V ports P between
# BV BP` and one `irqchain: between <chain> <name> <pri>` line per node it saw
# between the probe's server and its own. A server that leaves its interrupt
# unclaimed lets the fixture's lower server run on every pass, so:
#
# - T is at least 90 (the probe waits 100 frames);
# - V equals T exactly;
# - P equals N when no node sat between the two ports servers. Otherwise a
#   node in between may claim some ports interrupts itself, so its lines are
#   reported and the ports server rests on the VBlank result, which uses the
#   same return path.
#
# Prints one line per failure on stderr and returns 1 on any failure.
irq_chain_check() {
    local label="$1" probe="$2" chain="$3"
    local t n v p bv bp line first=1 ok=1

    if [[ "${probe}" =~ ^irq:\ ok\ ticks\ ([0-9]+)\ ports\ ([0-9]+)$ ]]; then
        t="${BASH_REMATCH[1]}"
        n="${BASH_REMATCH[2]}"
    else
        echo "${label}: unexpected probe output '${probe}'" >&2
        return 1
    fi
    if [ -z "${chain}" ]; then
        echo "${label}: the fixture printed nothing" >&2
        return 1
    fi
    while IFS= read -r line; do
        if [ "${first}" -eq 1 ]; then
            first=0
            if [[ "${line}" =~ ^irqchain:\ ok\ vblank\ ([0-9]+)\ ports\ ([0-9]+)\ between\ ([0-9]+)\ ([0-9]+)$ ]]; then
                v="${BASH_REMATCH[1]}"
                p="${BASH_REMATCH[2]}"
                bv="${BASH_REMATCH[3]}"
                bp="${BASH_REMATCH[4]}"
            else
                echo "${label}: unexpected fixture output '${line}'" >&2
                return 1
            fi
        elif [[ "${line}" =~ ^irqchain:\ between\ (vertb|ports)\ .+\ -?[0-9]+$ ]]; then
            echo "${label}: ${line#irqchain: }"
        else
            echo "${label}: unexpected fixture line '${line}'" >&2
            ok=0
        fi
    done <<< "${chain}"
    if [ "${t}" -lt 90 ]; then
        echo "${label}: the probe counted only ${t} ticks in 100 frames" >&2
        ok=0
    fi
    if [ "${v}" -ne "${t}" ]; then
        echo "${label}: the VBlank server after the probe's ran ${v} times for ${t} probe ticks" >&2
        ok=0
    fi
    if [ "${bp}" -eq 0 ]; then
        if [ "${p}" -ne "${n}" ]; then
            echo "${label}: the ports server after the probe's ran ${p} times for ${n} probe calls" >&2
            ok=0
        fi
    else
        echo "${label}: ${bp} ports node(s) in between; the ports count rests on the VBlank result (ports ${p}, probe ${n})"
    fi
    if [ "${ok}" -eq 1 ]; then
        echo "${label}: ok ticks ${t} vblank ${v} ports ${n}/${p} between ${bv} ${bp}"
        return 0
    fi
    return 1
}
