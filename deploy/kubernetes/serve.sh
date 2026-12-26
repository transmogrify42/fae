#!/bin/bash
# Runs both parts of the service in a pod. If one of them ends, the pod starts again.
mkdir --parents /etc/fae
cp --dereference /settings/* /etc/fae/
# All pods have the same certificate, so the gateway needs to know only one fingerprint.
install --directory --owner=fae --mode=700 /var/lib/fae
install --owner=fae --mode=600 /certificate/* /var/lib/fae/

end() {
    # Desktops end first, so that their programs can save what they have to.
    pkill --full '^/usr/local/bin/fae serve-desktop'
    while pgrep --full '^/usr/local/bin/fae service login-one' >/dev/null; do sleep 0.2; done
    exit 0
}
trap end TERM

fae service login &
setpriv --reuid=fae --regid=fae --init-groups --inh-caps=+net_bind_service \
    --ambient-caps=+net_bind_service fae service run &
wait -n
exit 1
