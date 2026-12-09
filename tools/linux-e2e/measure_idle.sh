#!/bin/sh
# Measure a running daemon's idle cost: CPU time and wakeups (context
# switches, all threads) over a window while the controller is untouched.
#
#   tools/linux-e2e/measure_idle.sh <pid> [seconds]
#
# Prints: cpu_ms, voluntary/involuntary context switches, wakeups/s.
set -eu
PID=$1
SECS=${2:-10}
TICKS=$(getconf CLK_TCK)

snapshot() {
    cpu=$(awk '{print $14 + $15}' "/proc/$PID/stat")
    vol=0
    invol=0
    for t in /proc/"$PID"/task/*; do
        v=$(awk '/^voluntary_ctxt_switches/ {print $2}' "$t/status")
        i=$(awk '/^nonvoluntary_ctxt_switches/ {print $2}' "$t/status")
        vol=$((vol + v))
        invol=$((invol + i))
    done
    echo "$cpu $vol $invol"
}

set -- $(snapshot)
c0=$1 v0=$2 i0=$3
sleep "$SECS"
set -- $(snapshot)
c1=$1 v1=$2 i1=$3

cpu_ms=$(( (c1 - c0) * 1000 / TICKS ))
vol=$((v1 - v0))
invol=$((i1 - i0))
echo "window=${SECS}s cpu_ms=$cpu_ms voluntary=$vol involuntary=$invol wakeups_per_s=$(( (vol + invol) / SECS ))"
