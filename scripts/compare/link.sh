#!/bin/bash
# link.sh check | bad | stairs | chaos | good | STEP: changes the container's connection, as root in the container. All that it sends goes through
# this, TCP and UDP alike, so every product meets the same trouble at the same time.
# STEP is a bandwidth such as 250k or 20m, with a round trip of 40 ms, or a round trip such as 150ms, with 20 Mbit/s. Or one trouble
# alone, with 20 Mbit/s and 40 ms: loss1, loss5 (percent), uneven (30 ms more or less). "together" is 1%, 30 ms and 150 ms at once.
line() { # KBIT MS MORE...
    local rate=$1 delay=$2 packets
    shift 2
    # What is on its way, and a queue of 0.2 s as in an ordinary router.
    packets=$((rate * (delay + 200) / 12000)); [ $packets -lt 12 ] && packets=12
    # netem would change the order of packets, so its own queue is replaced by a plain one.
    tc qdisc replace dev eth0 root handle 1: netem limit $packets rate ${rate}kbit delay ${delay}ms "$@" &&
        tc qdisc replace dev eth0 parent 1:1 handle 10: pfifo limit $packets
}
case $1 in
check) line 20000 40 2>/dev/null || { echo "This Linux has no netem (sch_netem), so only the link \"good\" works"; exit 1; } ;;
good) pkill -f "link.sh (bad|stairs|chaos)"; tc qdisc del dev eth0 root 2>/dev/null; true ;;
loss*) line 20000 40 loss ${1#loss}% ;;
uneven) line 20000 40 30ms ;;
together) line 20000 150 30ms loss 1% ;;
stairs) for rate in 50000 10000 2000 500 2000 10000 50000; do line $rate 40; sleep 10; done ;;
*k) line ${1%k} 40 ;;
*m) line ${1%m}000 40 ;;
*ms) line 20000 ${1%ms} ;;
chaos)  # Everything changes at once, all the time. It looks random, but is the same each time and for every product.
    RANDOM=12
    rates=(500 1000 2000 5000 10000 20000 50000 100000) delays=(5 20 40 80 150 300) losses=(0 0 0 1 2 5) unevens=(0 0 10 30 60)
    while :; do
        rate=${rates[RANDOM % 8]} delay=${delays[RANDOM % 6]} loss=${losses[RANDOM % 6]} uneven=${unevens[RANDOM % 5]}
        [ $uneven -gt $delay ] && uneven=$delay
        line $rate $delay ${uneven}ms loss $loss%
        sleep $((RANDOM % 5 + 1)).$((RANDOM % 10))
        # One time in six, nothing gets through for a moment.
        [ $((RANDOM % 6)) = 0 ] && { line $rate $delay loss 100%; sleep 0.$((RANDOM % 8 + 2)); }
    done ;;
bad) while :; do
        line 20000 40; sleep 8
        line 20000 40 30ms loss 5%; sleep 4   # packets get lost, and come at uneven times
        line 20000 40; sleep 6
        line 1000 40; sleep 4                 # suddenly slow
        line 20000 40; sleep 5
        line 20000 40 loss 100%; sleep 1      # nothing gets through
        line 20000 40; sleep 2
    done ;;
*) echo "Unknown: $1"; exit 1 ;;
esac
