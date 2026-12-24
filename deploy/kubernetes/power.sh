#!/bin/sh
# The gateway runs this when it needs a pod, or doesn't need it any more: power.sh on|off NAME
set -e
case $1 in
on)
    # It fails while the last pod with this name is ending. The gateway tries again then.
    sed "s/NAME/$2/" "$(dirname "$0")/pod.yaml" | kubectl create --filename=-
    ;;
off)
    kubectl delete pod "$2" --ignore-not-found --wait=false
    ;;
esac
