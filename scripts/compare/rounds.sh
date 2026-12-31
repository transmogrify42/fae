#!/bin/bash
# Runs the comparison several times, so that chance can be told from a difference: rounds.sh ROUNDS cpu|gpu PRODUCTS TESTS
# [LINKS]. With LINKS, a line "# done" says what is complete.
# Each round starts every product anew, in another order, and counts as one sample. The pictures of a session are kept by round.
# stats.py says what the rounds show. What ~/fae-tests/compare.txt has already isn't measured again, so this goes on where it
# stopped, and more rounds can be added later.
cd "$(dirname "$0")" || exit 1
T=~/fae-tests
links=${5:-good} kind=$2; [ "${SIZE%x*}" = 3840 ] && kind=${2}4k; [ "$RATE" ] && kind=$2$RATE
finished() { # ROUND PRODUCT TEST
    [ "$links" = good ] || { grep -qxF "# done $1 $kind $2 $3 $links" $T/compare.txt; return; }
    local needed=3
    # Measured several times in one session, or once.
    case $3 in *video) needed=5 ;; letter|click|move|menu) needed=1 ;; esac
    [ "$(awk -F'|' -v round="$1" -v p="$2" -v t="$3" -v kind="$kind" '/^# round /{ split($0, a, " "); r = a[3] } r == round && $1 == kind && $2 == "good" && $3 == p && $4 == t' $T/compare.txt 2>/dev/null | wc -l)" -ge $needed ]
}
for round in $(seq $1); do
    for what in $(shuf -e $4); do
        for p in $(shuf -e $3); do
            finished $round $p $what && continue
            echo "# round $round" >>$T/compare.txt
            ./run.sh $2 $p $what "$links"
            [ "$links" = good ] || echo "# done $round $kind $p $what $links" >>$T/compare.txt
            mkdir -p $T/pictures/$round
            mv $T/compare-$kind-*-$p-$what.jpg $T/pictures/$round/ 2>/dev/null
        done
    done
done
