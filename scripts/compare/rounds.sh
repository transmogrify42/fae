#!/bin/bash
# Runs the comparison several times, so that chance can be told from a difference: rounds.sh ROUNDS cpu|gpu PRODUCTS TESTS [LINKS]
# Each round starts every product anew, in another order, and counts as one sample. The pictures of a session are kept by round.
# stats.py says what the rounds show. More rounds can be added later.
cd "$(dirname "$0")" || exit 1
T=~/fae-tests; links=${5:-good}
last=$(grep -oE '^# round [0-9]+' $T/compare.txt 2>/dev/null | awk '{ print $3 }' | sort -n | tail -1)
for round in $(seq $((${last:-0} + 1)) $((${last:-0} + $1))); do
    for what in $(shuf -e $4); do
        for p in $(shuf -e $3); do
            echo "# round $round" >>$T/compare.txt
            ./run.sh $2 $p $what "$links"
            mkdir -p $T/pictures/$round
            mv $T/compare-$2-*-$p-$what.jpg $T/pictures/$round/ 2>/dev/null
        done
    done
done
