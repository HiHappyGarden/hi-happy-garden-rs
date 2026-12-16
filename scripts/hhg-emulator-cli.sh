#!/usr/bin/env bash
#
# Hi Happy Garden
# Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
#
# This program is free software; you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation; either version 2 of the License, or
# any later version.
#
# Client of the hhg-emulator control socket: sends one command and prints
# the reply, keeps the screen on view, or turns the keyboard into the
# encoder and the front panel button. The shield faults of
# documents/hardware_shield.md §7 are injected with scenario, or one by one
# with the emulator commands fault, load and supply; fb, valve and oc force a
# single signal over the shield model.
#
# Needs socat, or an nc with Unix socket support (-U -N).

set -euo pipefail

USAGE="\
Usage: $(basename "$0") [--control <socket>] <command> [args...]
       $(basename "$0") [--control <socket>] monitor [seconds]
       $(basename "$0") [--control <socket>] [--hold <ms>] auto
       $(basename "$0") [--control <socket>] scenario <name> [zone]

Options:
  --control <socket>  control socket path (default: \$XDG_RUNTIME_DIR/hhg-emulator.sock,
                      or /tmp/hhg-emulator.sock)
  --hold <ms>         auto: a key held longer than this is a long press, keep it above
                      the keyboard repeat delay (default: 700)
  -h, --help          print this help

Commands:
  monitor [seconds]   redraw the screen every [seconds], 0.5 by default (Ctrl+C to stop)
  auto                the keyboard drives the board (q or Ctrl+C to stop):
                        right / left          enc cw 1 / enc ccw 1
                        enter / held down     enc click / enc long
                        backspace / held down btn click / btn long
  scenario <name> [zone]
                      shield reset, then the fault of hardware_shield.md §7, then the
                      status; zone is 1-4 (default 1):
                        normal              no fault (same as reset)
                        short [zone]        valve shorted: OcFault, feedback dead, > 1 A
                        open [zone]         valve disconnected: feedback live, no current
                        noclose [zone]      relay not closing: feedback dead, no current
                        welded [zone]       relay welded: live and drawing with K5 on
                        rest-current [zone] relay and K5 welded: current at rest
                        master-welded       K5 welded: zones fed without K5
                        master-noclose      K5 not closing: no zone ever fed
                        mv-open             master valve disconnected: no MV base current
                        mv-short            master valve shorted: OcFault as K5 closes
                        no24v               no 24 V on the DC bus
                        low24v              DC bus under the 20 V threshold (~18 V)
                        no-relays-feed-back shield without the relay feedback logic
                                            (GPIO 5 high): the §7 checks are skipped
                        reset               repair everything, release the overrides
                        list                these names
  anything else       sent to the emulator as it is, \"help\" lists the commands

Examples:
  status              relays, master, zone feedback, LEDs, valve current, supply, overcurrent,
                      relay feedback logic, shield faults, loads and bus, WiFi
  scenario short 2    zone 2 shorts as soon as it is switched on
  fault 3 open        zone 3 valve disconnected, on top of the current faults
  fault clear         repair every load
  load 1 450          zone 1 valve holds 450 mA
  supply off          no 24 V on the DC bus, supply on to restore
  fb 1 live           force zone 1 feedback live, fb 1 float to release
  valve 1200          force the valve current sense to 1200 (raw 12 bit ADC)
  oc fault            force the overcurrent comparator, oc clear to release"

SOCKET="${XDG_RUNTIME_DIR:-/tmp}/hhg-emulator.sock"
HOLD_MS=700

# Once the command is sent the emulator answers and closes: wait for that,
# a long press keeps it busy for almost a second
if command -v socat >/dev/null; then
    connect() { socat -t 30 - "UNIX-CONNECT:${SOCKET}"; }
elif command -v nc >/dev/null; then
    connect() { nc -U -N "${SOCKET}"; }
else
    echo "socat or nc needed to reach the emulator" >&2
    exit 1
fi

# Sends one command line, the reply goes to stdout
send() {
    if [[ ! -S "${SOCKET}" ]]; then
        echo "no emulator on ${SOCKET}" >&2
        return 1
    fi
    printf '%s\n' "$*" | connect
}

# One command and its reply, failing on an ERR reply
command_mode() {
    # The emulator writes the image from its own directory, not from ours
    if [[ "${1:-}" == "display" && "${2:-}" == "pbm" && $# -eq 3 ]]; then
        set -- display pbm "$(realpath -m -- "$3")"
    fi

    local reply
    reply="$(send "$@")" || exit 1
    printf '%s\n' "${reply}"
    [[ "${reply}" != ERR* ]]
}

SCENARIOS=(normal short open noclose welded rest-current master-welded master-noclose mv-open mv-short no24v low24v no-relays-feed-back reset list)

# Shield reset, then the commands of one fault scenario, then the status
scenario_mode() {
    local name="${1:-}" zone="${2:-1}"
    local -a commands=()

    if [[ -z "${name}" || "${name}" == "list" ]]; then
        printf '%s\n' "${SCENARIOS[@]}"
        [[ -n "${name}" ]]
        return
    fi
    if [[ ! "${zone}" =~ ^[1-4]$ ]]; then
        echo "bad zone: ${zone} (1-4)" >&2
        exit 1
    fi

    case "${name}" in
        normal | reset) ;;
        short | open | noclose | welded) commands=("fault ${zone} ${name}") ;;
        rest-current) commands=("fault ${zone} welded" "fault master welded") ;;
        master-welded) commands=("fault master welded") ;;
        master-noclose) commands=("fault master noclose") ;;
        mv-open) commands=("fault master open") ;;
        mv-short) commands=("fault master short") ;;
        no24v) commands=("supply off") ;;
        # 18 V at about 94 counts per volt, under the 1880 of 20 V
        low24v) commands=("supply 1700") ;;
        # FaultBackEnabled shorted high: relays skip the §7 checks, K5 left alone
        no-relays-feed-back) commands=("gpio 5 high") ;;
        *)
            printf 'unknown scenario: %s\n\n%s\n' "${name}" "${USAGE}" >&2
            exit 1
            ;;
    esac

    local command reply
    for command in "shield reset" "${commands[@]}"; do
        reply="$(send "${command}")" || exit 1
        if [[ "${reply}" == ERR* ]]; then
            printf '%s: %s\n' "${command}" "${reply}" >&2
            exit 1
        fi
        printf '%-22s %s\n' "${command}" "${reply}"
    done
    echo
    send status
}

monitor_mode() {
    local interval="${1:-0.5}"
    exec watch -t -n "${interval}" -x "$0" --control "${SOCKET}" display
}

# Sends a command from auto mode, on one line with its reply
auto_send() {
    local reply
    reply="$(send "$@" 2>&1)" || true
    printf '%-12s %s\n' "$*" "${reply}"
}

# Reads one key into KEY, waiting at most $1 seconds when given: arrows come
# as an escape sequence, enter as a newline
read_key() {
    KEY=""
    if [[ $# -gt 0 ]]; then
        IFS= read -rsn1 -d '' -t "$1" KEY || return 1
    else
        IFS= read -rsn1 -d '' KEY || return 1
    fi
    if [[ "${KEY}" == $'\e' ]]; then
        local rest=""
        IFS= read -rsn2 -d '' -t 0.05 rest || true
        KEY+="${rest}"
    fi
}

# Enter or backspace: held down, the keyboard repeat sends it again before the
# hold time is over. A different key in the meantime ends a click, and is
# left in PENDING for the main loop.
press() {
    local key="$1" target="$2" hold
    hold="$(printf '%d.%03d' $((HOLD_MS / 1000)) $((HOLD_MS % 1000)))"

    if ! read_key "${hold}"; then
        auto_send "${target}" click
    elif [[ "${KEY}" == "${key}" ]]; then
        auto_send "${target}" long
        # The rest of the repeat, until the key is let go
        while read_key 0.15 && [[ "${KEY}" == "${key}" ]]; do :; done
        if [[ "${KEY}" != "${key}" ]]; then
            PENDING="${KEY}"
        fi
    else
        auto_send "${target}" click
        PENDING="${KEY}"
    fi
}

auto_mode() {
    if [[ ! -t 0 ]]; then
        echo "auto needs a terminal" >&2
        exit 1
    fi
    send status >/dev/null || exit 1

    # Global: the EXIT trap runs once this function is gone
    STTY_SAVED="$(stty -g)"
    trap 'stty "${STTY_SAVED}"' EXIT
    trap 'exit 0' INT TERM
    stty -echo -icanon min 1

    echo "auto on ${SOCKET}: right/left encoder, enter encoder button, backspace front button, q to quit"

    PENDING=""
    while true; do
        if [[ -n "${PENDING}" ]]; then
            KEY="${PENDING}"
            PENDING=""
        else
            read_key || break
        fi

        case "${KEY}" in
            $'\e[C' | $'\eOC') auto_send enc cw 1 ;;
            $'\e[D' | $'\eOD') auto_send enc ccw 1 ;;
            $'\n' | $'\r') press "${KEY}" enc ;;
            $'\x7f' | $'\b') press "${KEY}" btn ;;
            q | Q) break ;;
        esac
    done
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --control | --hold)
            if [[ $# -lt 2 ]]; then
                printf '%s needs a value\n\n%s\n' "$1" "${USAGE}" >&2
                exit 1
            fi
            if [[ "$1" == "--control" ]]; then
                SOCKET="$2"
            elif [[ "$2" =~ ^[0-9]+$ ]]; then
                HOLD_MS="$2"
            else
                echo "--hold needs milliseconds: $2" >&2
                exit 1
            fi
            shift 2
            ;;
        -h | --help)
            echo "${USAGE}"
            exit 0
            ;;
        *) break ;;
    esac
done

if [[ $# -eq 0 ]]; then
    echo "${USAGE}" >&2
    exit 1
fi

case "$1" in
    monitor) shift; monitor_mode "$@" ;;
    auto) auto_mode ;;
    scenario) shift; scenario_mode "$@" ;;
    *) command_mode "$@" ;;
esac
