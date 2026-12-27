#!/bin/bash
# Installs, updates and removes the packages on clean systems with systemd, while the service and
# a desktop run. The commands are those of the documentation. Run it from the repository, on a
# computer with Docker and what scripts/package-linux.sh needs:
#
#   scripts/test-packages.sh dist [IMAGE...]
#
# It signs with a key that it makes and throws away. Ports 443 and 8123 have to be free.
set -euo pipefail
cd "$(dirname "$0")/.."
dist=$(realpath "${1:?the folder with the program}")
shift
images=("$@")
if [ ${#images[@]} = 0 ]; then
    images=(debian:12 debian:13 ubuntu:22.04 ubuntu:24.04 rockylinux/rockylinux:8 rockylinux/rockylinux:10 fedora:43)
fi

work=$(mktemp -d)
server=
stop() {
    [ -z "$server" ] || kill "$server"
    rm -rf "$work"
}
trap stop EXIT
web=http://127.0.0.1:8123
export GNUPGHOME=$work/keys
mkdir -m 700 "$GNUPGHOME"
gpg --batch --quiet --passphrase '' --quick-gen-key "Test <test@example.com>" rsa3072 sign never
key=$(gpg --list-keys --with-colons | awk -F: '/^fpr/ {print $10; exit}')

# Everything is on this computer instead of the internet.
local_only() {
    sed "s|https://transmogrify42.github.io/fae|$web/now|g
         s|https://github.com/transmogrify42/fae/releases/latest/download|$web/now/linux|g"
}

# The commands of a part of the documentation.
documented() {
    awk -v title="## $1" '
        $0 == title { here = 1 }
        here && code && /^```/ { exit }
        here && code
        here && /^```sh/ { code = 1 }' docs/site/src/content/docs/start/install.md | local_only
}
mkdir "$work/steps"
documented "Debian and Ubuntu" >"$work/steps/debian-install"
documented "Red Hat, Rocky and Fedora" >"$work/steps/redhat-install"
for system in Debian "Red Hat"; do
    name=${system/Red Hat/redhat}
    documented Updates | grep "# $system" >"$work/steps/${name,,}-update"
    documented Uninstalling | grep "# $system" >"$work/steps/${name,,}-remove"
done

for version in 1.0.0 1.0.1; do
    folder=$work/$version
    mkdir "$folder"
    ln -s "$dist/fae" "$folder/fae"
    [ ! -f "$dist/licenses.txt" ] || ln -s "$dist/licenses.txt" "$folder/"
    VERSION=$version scripts/package-linux.sh "$folder" "$key" "$web/now/linux" >/dev/null
    cp "$folder/linux/fae.asc" "$folder/"
    for file in fae.repo fae.sources; do
        local_only <"docs/site/public/$file" >"$folder/$file"
    done
done
(cd "$work" && exec python3 -m http.server 8123 --bind 127.0.0.1 >/dev/null 2>&1) &
server=$!

cat >"$work/test" <<'EOF'
set -euo pipefail
step=$1
export DEBIAN_FRONTEND=noninteractive
if command -v apt-get >/dev/null; then
    system=debian
    echo 'APT::Get::Assume-Yes "true";' >/etc/apt/apt.conf.d/50yes
else
    system=redhat
    [ $step != install ] || echo assumeyes=1 >>/etc/dnf/dnf.conf
    # It looks for updates only every two days.
    dnf clean -q expire-cache
fi
sudo() { "$@"; }
. "/steps/$system-$step"
case $step in
install)
    fae service setup
    systemctl is-active fae fae-login
    useradd -m zoe
    runuser -l zoe -c 'fae start :5 -- sleep 1000'
    systemctl show --property MainPID fae >/tmp/before
    ;;
update)
    { dpkg-query --show fae || rpm -q fae; } 2>/dev/null | grep 1.0.1
    systemctl is-active fae fae-login
    ! systemctl show --property MainPID fae | cmp --quiet /tmp/before
    runuser -l zoe -c 'fae list; fae url :5; fae people :5'
    ;;
remove)
    ! command -v fae
    ! systemctl is-active fae
    [ ! -e /etc/systemd/system/fae.service ]
    [ -e /etc/pam.d/fae ]
    pgrep -u zoe sleep
    ;;
esac
EOF

failed=0
for image in "${images[@]}"; do
    name=fae-packages-$$
    docker build -q --network host -t "$name" - >/dev/null <<EOF
FROM $image
RUN if command -v apt-get; then apt-get update && apt-get install -y systemd curl ca-certificates; \
    else dnf install -y systemd curl procps-ng util-linux; fi
CMD ["/usr/lib/systemd/systemd"]
EOF
    ln -sfn 1.0.0 "$work/now"
    docker run -d --network host --privileged --cgroupns=private --tmpfs /run \
        -v "$work/steps:/steps:ro" --name "$name" "$name" >/dev/null
    until docker exec "$name" systemctl is-system-running 2>/dev/null | grep -q "running\|degraded"; do
        sleep 1
    done
    result=works
    for step in install update remove; do
        [ $step != update ] || ln -sfn 1.0.1 "$work/now"
        if ! docker exec -i "$name" bash -s $step <"$work/test" >"$work/log" 2>&1; then
            result="can't $step"
            tail -n 20 "$work/log"
            failed=1
            break
        fi
    done
    echo "$image: $result"
    docker rm --force "$name" >/dev/null
    docker rmi "$name" >/dev/null
done
exit $failed
