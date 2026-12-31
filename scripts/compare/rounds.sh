#!/bin/bash
# Runs the comparison several times, so that chance can be told from a difference: rounds.sh ROUNDS cpu|gpu PRODUCTS TESTS
# Each round starts every product anew, in another order, and counts as one sample. The pictures of a session are kept by round.
# stats.py says what the rounds show. What ~/fae-tests/compare.txt has already isn't measured again, so this goes on where it
# stopped, and more rounds can be added later.
cd "$(dirname "$0")" || exit 1
T=~/fae-tests
finished() { # ROUND PRODUCT TEST
    local needed=3
    case $3 in *video) needed=5 ;; letter) needed=1 ;; esac
    [ "$(awk -F'|' -v round="$1" -v p="$2" -v t="$3" '/^# round /{ split($0, a, " "); r = a[3] } r == round && $3 == p && $4 == t' $T/compare.txt 2>/dev/null | wc -l)" -ge $needed ]
}
for round in $(seq $1); do
    for what in $(shuf -e $4); do
        for p in $(shuf -e $3); do
            finished $round $p $what && continue
            echo "# round $round" >>$T/compare.txt
            ./run.sh $2 $p $what good
            mkdir -p $T/pictures/$round
            mv $T/compare-$2-*-$p-$what.jpg $T/pictures/$round/ 2>/dev/null
        done
    done
done
