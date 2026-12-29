#!/bin/bash
# Runs two gateways and ten servers on this computer, lets 200 people sign in, and then breaks things.
# Run it as root after `cargo build --release --bins --examples -p fae-cli -p fae-client`:
#
#   scripts/test-cluster.sh [FOLDER WITH fae AND examples/crowd] [HOW MANY PEOPLE]
#
# It needs Linux with Xwayland, iproute2, Python 3 and about 100 MB of memory for each person. So 200 people need more
# than 20 GB, and 120 fit into 16 GB. Every server has its own network, files, accounts and load, and nothing on this
# computer changes. It takes about eight minutes.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
built=$(realpath "${1:-$here/../target/release}")
people=${2:-200}
password=$(head -c 12 /dev/urandom | base64)
failed=0

[ "$(id -u)" = 0 ] || { echo "Only root can do this"; exit 1; }
work=$(mktemp -d /run/fae-cluster-XXXX)
chmod 755 "$work"
mount -t tmpfs -o mode=755 cluster "$work"
install "$built/fae" "$built/examples/crowd" "$work/"
servers=$(seq -f "c%g" 10)
net=10.78.0

# Computers

leader() { cat "$work/$1/pid" 2>/dev/null; }
is_on() { kill -0 "$(leader "$1")" 2>/dev/null; }
on() { # COMPUTER COMMAND...
    local computer=$1
    shift
    nsenter --target "$(leader "$computer")" --mount --uts --net --pid -- "$@"
}
make_computer() { # NAME NUMBER
    local own=$work/$1
    mkdir -p "$own"/{lib,log,home}
    cp -a /etc "$own/etc"
    rm -rf "$own/etc/fae" "$own/etc/pam.d/fae"
    mkdir "$own/etc/fae"
    # The real load is that of all of them together.
    echo "0.10 0.10 0.10 1/100 1" >"$own/loadavg"
    printf "MemTotal: 1000 kB\nMemAvailable: 900 kB\n" >"$own/meminfo"
    ip netns add "fae-$1"
    ip -n fae-lan link add "$1" type veth peer name eth0 netns "fae-$1"
    ip -n fae-lan link set "$1" master lan up
    ip -n "fae-$1" addr add "$net.$2/24" dev eth0
    ip -n "fae-$1" link set eth0 up
    ip -n "fae-$1" link set lo up
    boot "$1"
    on "$1" "$work/fae" service setup >"$own/setup.log" 2>&1
    on "$1" chown fae: /var/lib/fae
}
boot() { # COMPUTER
    local own=$work/$1
    rm -f "$own/ready"
    nsenter --net="/run/netns/fae-$1" unshare --mount --uts --pid --fork bash -c '
        own=$0
        mount --make-rprivate /
        mkdir -p /var/lib/fae /var/log/fae /run/fae /run/user
        mount --bind "$own/etc" /etc
        mount --bind "$own/home" /home
        mount --bind "$own/lib" /var/lib/fae
        mount --bind "$own/log" /var/log/fae
        mount -t tmpfs -o mode=755 run /run/fae
        mount -t tmpfs -o mode=755 run /run/user
        mount -t tmpfs -o mode=1777 tmp /tmp
        mount -t proc proc /proc
        mount --bind "$own/loadavg" /proc/loadavg
        mount --bind "$own/meminfo" /proc/meminfo
        hostname "${own##*/}"
        touch "$own/ready"
        while :; do sleep 1000 & wait; done' "$own" </dev/null >>"$own/computer.log" 2>&1 &
    until [ -e "$own/ready" ]; do sleep 0.05; done
    pgrep --parent $! >"$own/pid"
}
crash() { # COMPUTER: like pulling its plug
    ip -n fae-lan link set "$1" down
    kill -KILL "$(leader "$1")"
}
start() { # COMPUTER
    on "$1" sh -c "setsid $work/fae service login >>/var/log/fae/login.log 2>&1 </dev/null &
        sleep 0.3
        setsid setpriv --reuid=fae --regid=fae --init-groups --inh-caps=+net_bind_service \
            --ambient-caps=+net_bind_service env FAE_CERTIFICATE=/etc/fae/tls.pem \
            FAE_KEY=/etc/fae/tls.key $work/fae service run >>/var/log/fae/run.log 2>&1 </dev/null &"
}
stop() { # COMPUTER SIGNAL: ends the service, and leaves the desktops
    on "$1" pkill "-$2" --full "^$work/fae service (run|login)$"
}
tidy() {
    trap - EXIT
    local computer
    for computer in gate spare $servers; do
        # Everything in it ends with it.
        is_on "$computer" && kill -KILL "$(leader "$computer")"
        ip netns del "fae-$computer" 2>/dev/null
    done
    kill $(jobs -p) 2>/dev/null
    wait 2>/dev/null
    ip netns del fae-lan
    umount --lazy "$work" && rmdir "$work"
}

# Questions

ask() { # WHAT [ORDER]
    ip netns exec fae-lan curl --silent --max-time 30 --noproxy "*" --cacert "$work/tls.pem" --resolve "gate:443:$net.100" \
        --header "Authorization: Bearer $token" ${2:+--data "$2"} "https://gate/api/$1"
}
desktops() { # each server with how many it has, or "away"
    ask status | python3 -c '
import json, sys
for server in json.load(sys.stdin).get("servers", []):
    about = server.get("desktops")
    print(server["name"], "away" if about is None else len(about))'
}
here_now() { # how many people see their desktop
    python3 -c '
import sys
here = {}
for line in sys.stdin:
    count, person, what = line.split(" ", 2)
    here[person] = what.startswith("sees")
print(sum(here.values()))' <"$work/seen"
}
wait_for() { # SECONDS COMMAND...
    local until=$((SECONDS + $1))
    shift
    until "$@"; do
        [ $SECONDS -lt $until ] || return 1
        sleep 0.5
    done
}
are_here() { [ "$(here_now)" -ge "$1" ]; }
running() { pgrep --full "^$work/fae serve-desktop" | sort | tr '\n' ' '; }
running_on() { on "$1" pgrep --full "^$work/fae serve-desktop" | wc -l; }
check() { # WHAT COMMAND...
    local what=$1
    shift
    if "$@"; then echo "  ok      $what"; else echo "  FAILED  $what"; failed=1; fi
}

# Setting up

trap tidy EXIT
trap 'exit 1' INT TERM
echo "== A gateway and ten servers"
# A network of its own, where the firewall of this computer doesn't count.
ip netns add fae-lan
ip -n fae-lan link add lan type bridge
ip -n fae-lan addr add $net.200/24 dev lan
ip -n fae-lan link set lan up
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj /CN=gate \
    -addext subjectAltName=DNS:gate -keyout "$work/tls.key" -out "$work/tls.pem" 2>/dev/null
# So little that it can be full soon.
mkdir -p "$work/gate/lib"
mount -t tmpfs -o size=4m,mode=755 small "$work/gate/lib"
make_computer gate 100
# It takes over the gateway's address when that fails.
make_computer spare 101
number=0
for server in $servers; do
    number=$((number + 1))
    make_computer "$server" $number
    echo "$net.$number $server" | tee -a "$work/gate/etc/hosts" >>"$work/spare/etc/hosts"
done
for computer in gate spare $servers; do
    install --owner=fae --mode=600 "$work"/tls.{pem,key} "$work/$computer/etc/fae/"
done
[ "$(cat "$work"/*/setup.log | grep -c "as fae in another way")" = 12 ] || { echo "Can't set up:"; cat "$work"/*/setup.log; exit 1; }
trust=$(on gate "$work/fae" service key | grep -o 'service trust .*')
settings=$work/gate/etc/fae
# People who do CAD get other servers. The numbers fit the crowd below.
office=$((people * 7 / 8))
most=$((people * 3 / 20))
cat >"$settings/servers.toml" <<END
[power]
command = ["/etc/fae/power.sh"]
idle-minutes = 1
ready = 1
desktops = $most

END
for server in $servers; do
    echo "create = true" >"$work/$server/etc/fae/accounts.toml"
    on "$server" "$work/fae" $trust | sed -n '/^\[\[/,$p' >>"$settings/servers.toml"
done
cat >"$settings/pools.toml" <<END
[[pools]]
name = "Office"
servers = ["c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8"]
command = ["sleep", "infinity"]

[[pools]]
name = "CAD"
servers = ["c9", "c10"]
command = ["sleep", "infinity"]
END
# The gateway can't reach into other computers here, so it leaves a note.
printf '#!/bin/sh\necho "$1 $2" >>/var/log/fae/power\n' >"$settings/power.sh"
chmod 755 "$settings/power.sh"
touch "$work"/{gate,spare}/log/power "$work/seen"
tail --quiet --lines=0 --follow "$work"/{gate,spare}/log/power 2>/dev/null | while read -r what server; do
    if [ "$what" = off ]; then
        crash "$server"
    elif ! is_on "$server"; then
        sleep 10
        ip -n fae-lan link set "$server" up
        boot "$server"
        start "$server"
    fi
done &
{
    on gate "$work/fae" policy default
    echo 'permit (principal == Fae::Person::"test", action, resource);'
} >"$settings/policy.cedar"
token=$(on gate "$work/fae" service token test | grep -oE '[A-Za-z0-9_-]{40,}' | head -1)
seq 1 $((people + 5)) | sed "s|.*|person-&:$password:$((20000)):20000::/home/person-&:/bin/bash|" |
    awk -F: -v OFS=: '{ $3 += NR; $4 = $3; print }' >"$work/people"
for computer in gate spare; do on "$computer" newusers <"$work/people"; done

for computer in gate $servers; do start "$computer"; done
is_there() { desktops | grep -qE "^$1 [0-9]"; }
all_answer() { [ "$(desktops | grep -vc away)" = 10 ]; }
check "All servers answer" wait_for 20 all_answer

ip netns exec fae-c1 "$work/crowd" "fae://$net.100:443" 1 8 wrong Office >"$work/guesses" 2>&1 &
guesser=$!

echo "== $people people sign in"
for server in c6 c7 c8; do
    ask orders "{\"does\": \"turn\", \"server\": \"$server\", \"on\": false}" >/dev/null
done
# One has a busy processor, and another little memory left.
echo "64.00 64.00 64.00 9/100 1" >"$work/c1/loadavg"
printf "MemTotal: 1000 kB\nMemAvailable: 20 kB\n" >"$work/c9/meminfo"
begin=$SECONDS
some() { # FIRST HOW MANY POOL
    exec ip netns exec fae-lan "$work/crowd" "fae://$net.100:443" "$1" "$2" "$password" "$3" >>"$work/seen"
}
crowd() {
    some 1 "$office" Office &
    crowds=$!
    some $((office + 1)) $((people - office)) CAD &
    crowds="$crowds $!"
}
crowd
check "Everyone sees a desktop within five minutes" wait_for 300 are_here "$people"
echo "  It took $((SECONDS - begin)) s"
sed -n 's/.* after \(.*\) s$/\1/p' "$work/seen" | sort -n | awk '
    { all[NR] = $1 } END { print "  Each waited " all[int((NR + 1) / 2)] " s in the middle and " all[NR] " s at most" }'
desktops | paste -s -d, | sed 's/^/  /; s/,/, /g'
service=$(on gate pgrep --full "^$work/fae service run")
on gate grep VmRSS "/proc/$service/status" | awk '{ print "  The gateway takes " int($2 / 1024) " MB for it" }'
nobody_on() { desktops | grep -qE "^$1 (0|away)$"; }
check "Nobody got the busy server" nobody_on c1
check "Nobody got the server without memory" nobody_on c9
check "The gateway turned on servers when the others were full" grep -q "^on" "$work/gate/log/power"

check "Someone who guesses has to stop" grep -q "Too many attempts" "$work/guesses"
kill $guesser

echo "== A server is gone"
echo "0.10 0.10 0.10 1/100 1" >"$work/c1/loadavg"
moves() { grep -c " lost " "$work/seen"; }
length=$(wc -l <"$work/seen")
interrupted() { # how many people have lost their connection since then
    tail --lines=+$((length + 1)) "$work/seen" | awk '/is away/ { print $2 }' | sort -u | wc -l
}
had=$(desktops | awk '$1 == "c2" { print $2 }')
crash c2
begin=$SECONDS
all_noticed() { [ "$(interrupted)" -ge "$had" ]; }
wait_for 60 all_noticed
check "Its $had people get another desktop" wait_for 120 are_here "$people"
echo "  It took $((SECONDS - begin)) s"
check "Nobody else noticed" [ "$(interrupted)" = "$had" ]
ask orders '{"does": "turn", "server": "c2", "on": true}' >/dev/null
check "An administrator can turn it on again" wait_for 60 is_there c2

echo "== The gateway is gone"
before=$(running)
moved=$(moves)
crash gate
sleep 15
check "All desktops keep running" [ "$(running)" = "$before" ]
ip -n fae-lan link set gate up
boot gate
start gate
begin=$SECONDS
sleep 1
check "Everyone is back" wait_for 90 are_here "$people"
echo "  It took $((SECONDS - begin)) s"
check "They have the same desktops" [ "$(moves)" = "$moved" ]

echo "== The service on every server starts again"
for server in $servers; do is_on "$server" && stop "$server" KILL; done
sleep 1
for server in $servers; do is_on "$server" && start "$server"; done
sleep 12
check "Everyone is back" wait_for 60 are_here "$people"
check "All desktops keep running" [ "$(running)" = "$before" ]

echo "== The gateway fails, and a second one takes over"
on gate tar -C / -c etc/fae var/lib/fae | on spare tar -C / -x --preserve-permissions
start spare
# These are typing their passwords when it happens.
late=5
length=$(wc -l <"$work/seen")
some $((people + 1)) $late Office &
crowds="$crowds $!"
sleep 8
begin=$SECONDS
crash gate
# Usually keepalived does this.
sleep 3
ip -n fae-spare addr add $net.100/24 dev eth0
for computer in lan $servers; do ip -n "fae-$computer" neigh flush all; done
all_back() { [ "$(interrupted)" -ge "$people" ] && are_here $((people + late)); }
check "Everyone is back, and those who were signing in too" wait_for 120 all_back
echo "  It took $((SECONDS - begin)) s"
check "They have the same desktops" [ "$(moves)" = "$moved" ]
is_missing() { comm -23 <(tr ' ' '\n' <<<"$before" | sort) <(running | tr ' ' '\n' | sort) | grep -q .; }
check "All desktops keep running" eval '! is_missing'
before=$(running)
crash spare
ip -n fae-lan link set gate up
boot gate
start gate
for computer in lan $servers; do ip -n "fae-$computer" neigh flush all; done

# Fae has no database. What it remembers is in files of the gateway.
echo "== The gateway's disk is full"
kill $crowds
head -c 8M /dev/zero >"$work/gate/lib/filler" 2>/dev/null
stop gate KILL
sleep 1
start gate
: >"$work/seen"
crowd
check "Everyone can still sign in" wait_for 300 are_here "$people"
check "All desktops keep running" [ "$(running)" = "$before" ]
rm "$work/gate/lib/filler"

echo "== Everyone goes home"
kill $crowds
ask status | python3 -c '
import json, sys
for server in json.load(sys.stdin).get("servers", []):
    for desktop in server.get("desktops", []):
        print(json.dumps({"does": "end", "server": server["name"], "display": desktop["display"]}))' |
    while read -r order; do ask orders "$order"; echo; done | sort | uniq -c
check "An administrator can end all desktops" [ -z "$(running)" ]
are_off() { [ "$(desktops | grep -c away)" = 8 ]; }
check "The gateway turns off all servers but one of each kind" wait_for 240 are_off
grep -hE "panicked" "$work"/*/log/*.log && failed=1
[ $failed = 0 ] && echo "All passed" || echo "Something failed"
exit $failed
