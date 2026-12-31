#!/bin/bash
# Compares Fae with other products: the same GNOME and programs in a container, and each one's viewer beside it.
#
#   scripts/compare/run.sh cpu|gpu "app fae selkies kasm tiger" "video scroll letter" ["good bad bandwidth delay"]
#
# In "video", mpv hands each picture over through the main memory. In "gpuvideo", it draws them with OpenGL, as players usually do.
# "scroll" is a document in LibreOffice, and "web" a long page in Chrome.
# The link "good" has no limits. "bad" goes wrong every few seconds, see link.sh, and lasts a minute for each test. "bandwidth"
# goes from 250 kbit/s to 100 Mbit/s with a round trip of 40 ms, and "delay" from 5 to 400 ms with 20 Mbit/s.
# "app" is Fae's app, and "fae" is Fae in Chrome. "selkies-plain", "kasm-plain" and "tiger-plain" go
# without VirtualGL on a GPU. Selkies uses the GPU without it, and GNOME can crash with it. docs/GPU-TESTS.md says what has to be there
# first. SELKIES has more options for Selkies, and KASM for KasmVNC. The results are in ~/fae-tests/compare.txt, with a picture of each test beside it.
cd "$(dirname "$0")" || exit 1
here=$PWD T=~/fae-tests name=fae-compare mode=$1
[ -e $T/video.mp4 ] && [ -x $T/probe ] || { echo "Run scripts/gpu/prepare.sh first"; exit 1; }
exec 9>$T/lock
flock --nonblock 9 || { echo "It is running already"; exit 1; }
v() { env -u WAYLAND_DISPLAY -u XAUTHORITY DISPLAY=:98 "$@"; }
played=
b() { docker exec -u ubuntu $name env -i HOME=/home/ubuntu USER=ubuntu LANG=C.UTF-8 PATH=/tests/bin:/usr/bin:/bin "$@" </dev/null; }
root() { docker exec -u root $name bash /usr/local/bin/"$@"; }
bytes() { docker exec $name cat /sys/class/net/eth0/statistics/tx_bytes; }
bandwidth="250k 500k 1m 2m 5m 10m 20m 50m 100m"
delay="5ms 10ms 20ms 40ms 80ms 150ms 250ms 400ms"
say() { echo "$*" | tee -a $T/compare.txt; }
docker image inspect $name >/dev/null 2>&1 || docker build -t $name --build-arg http_proxy --build-arg https_proxy . || exit 1
gpu=
[ "$mode" = gpu ] && gpu="--gpus all -e NVIDIA_DRIVER_CAPABILITIES=all"
trap 'bash $here/view.sh; for p in $(pgrep -u $(id -u) -f "^Xvfb :98 "); do kill $p; done; docker rm -f $name >/dev/null 2>&1' EXIT
fresh() { # PRODUCT PLAIN: A new container, because some products don't start well a second time.
    docker rm -f $name >/dev/null 2>&1
    # GNOME needs systemd, which needs this much in a container. Without the last file, it announces all devices of this computer
    # again when it starts, to every desktop that runs here.
    docker run -d --name $name --privileged --tmpfs /run --tmpfs /run/lock --shm-size 1g -v $T:/tests:ro -v /dev/null:/etc/systemd/system/systemd-udev-trigger.service:ro $gpu $name >/dev/null || exit 1
    # A computer without a GPU has no devices for one. Privileged containers see those of this computer.
    [ "$mode" = cpu ] && docker exec $name mount -t tmpfs none /dev/dri
    id=$(docker inspect -f '{{.Id}}' $name)
    address=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' $name | awk '{print $1}')
    docker cp -q desk.sh $name:/usr/local/bin/desk.sh
    docker cp -q link.sh $name:/usr/local/bin/link.sh
    if [ "$mode" = gpu ]; then
        for library in gbm xcb xlib; do docker cp -q -L /usr/lib/x86_64-linux-gnu/libnvidia-egl-$library.so.1 $name:/usr/lib/x86_64-linux-gnu/; done
        # GNOME on Wayland finds the GPU in this list. The container doesn't get to see the computer's disks and other devices.
        (cd /run/udev && tar --force-local -c data/c226:* tags/*seat/c226:*) | docker exec -i $name sh -c 'mkdir -p /run/udev && tar -C /run/udev -x --no-same-owner && touch /run/udev/control'
        docker cp -q gpu.sh $name:/usr/local/bin/gpu.sh
        root gpu.sh
    fi
    for i in $(seq 40); do docker exec $name loginctl enable-linger ubuntu 2>/dev/null && break; sleep .5; done
    # Only what this product needs.
    local package needed=
    [ $1 = kasm ] && needed=kasmvncserver
    [ "$mode" = gpu ] && [ -z "$2" ] && [[ " selkies kasm tiger " = *" $1 "* ]] && needed="$needed virtualgl"
    for package in $needed; do docker exec $name bash -c "apt-get install -y -q /tests/bin/$package.deb >/dev/null 2>&1"; done
    sleep 3
}
one() { # PRODUCT WHAT LINK...: in one session
    local p=$1 base=${1%-plain} plain= work=$2 what=${2#gpu} crf=20 options=$SELKIES link url times seconds keys k sent since data m said
    [ $what = web ] && what=scroll
    shift 2
    # The same quality for all where the link has room for it. Selkies sends less by default, and its text is smeared while it
    # moves. On the other links, everything adapts as it does on its own.
    [ $what = scroll ] && crf=14
    [ $1 = good ] && options="--rate-control-mode=crf --video-crf=$crf-$crf $SELKIES"
    [ $p = $base ] || plain=1
    fresh $base $plain
    b env SELKIES="$options" KASM="$KASM" PLAIN=$plain timeout 60 bash /usr/local/bin/desk.sh start ${base/app/fae} $mode >$T/desk.log 2>&1
    say "# $p, $work: $(grep -a "OpenGL renderer" $T/desk.log || echo "no OpenGL")"
    url=$(b cat /home/ubuntu/$([ $p = app ] && echo link-app || echo link) 2>/dev/null | sed "s,//[^:/]*:,//$address:,")
    bash view.sh $base $address "$url" 9>&- # The test screen lives on, and must not keep the lock.
    for link in "$@"; do
        times=3 seconds=5 keys=60; [ $what = video ] && times=5; [ $what = letter ] && times=1
        [ $link = bad ] && times=1 seconds=60 keys=150
        case $link in [0-9]*) times=1 seconds=10 keys=30 ;; esac
        for k in $(seq $times); do
            if [ $what = video ] || [ -z "$played" ]; then
                said=$(b timeout 60 bash /usr/local/bin/desk.sh play $work 2>/dev/null)
                # GNOME crashes in some sessions with VirtualGL. Another one is measured then, and this line counts the broken ones.
                if [[ $said = *"numbers are wrong"* ]]; then
                    say "# $p, $work: broken session. $said"
                    played=; broken=$((broken + 1))
                    [ $broken -ge ${TRIES:-1} ] || one $p $work "$@"
                    return
                fi
            fi
            played=1
            [ $what = letter ] && { v xdotool mousemove 960 700 click 1; sleep 1; }
            if [ $link != good ]; then
                root link.sh check || return
                if [ $link = bad ]; then docker exec -d -u root $name bash /usr/local/bin/link.sh bad; else root link.sh $link; sleep 6; fi
            fi
            # From the top each time. Otherwise the text ends after a few times, and nothing moves.
            # At the viewer, as a person does. GNOME on Wayland also ignores a wheel that a program in the desktop turns.
            wheel=; [ $what = scroll ] && { v xdotool mousemove 900 700 click --repeat 600 --delay 5 4; sleep 1; v bash wheel.sh 9>&- & wheel=$!; sleep 1; }
            sent=$(bytes) since=$(date +%s.%N)
            python3 use.py $seconds $id >$T/use &
            if [ $what = letter ]; then m=$(v timeout 400 $T/probe keys $keys | sed -E 's/slow key [0-9]+: [0-9]+ ms, //g'); else m=$(v $T/probe $what $seconds); fi
            wait $!
            # The loop, and what it runs just now.
            [ -z "$wheel" ] || { pkill -u $(id -u) -f '^(bash wheel.sh|xdotool )'; wait $wheel; } 2>/dev/null
            data=$(echo "$sent $(bytes) $since $(date +%s.%N)" | awk '{ printf "%.2f Mbit/s", ($2 - $1) * 8 / 1e6 / ($4 - $3) }')
            [ $link = bad ] && [ $what != letter ] && m=$(python3 recovery.py <<<"$m")
            say "$mode|$link|$p|$work|$m|$data|$(cat $T/use)"
            v import -window root -resize 960x -quality 60 $T/compare-$mode-$link-$p-$work.jpg
            [ $what = video ] && [ $k = 1 ] && [ $link != bad ] && {
                v $T/probe pictures 6 >$T/pics
                say "$mode|$link|$p|quality|$(cd $T && python3 quality.py pics)"
                rm -f $T/pics
            }
            [ $link = good ] || root link.sh good
        done
    done
    played=
    bash view.sh
}
links=" ${4:-good} "
others=${links/ good / }
others=${others/bandwidth/$bandwidth}
others=${others/delay/$delay}
for p in $2; do
    for what in $3; do
        broken=0
        [[ $links = *" good "* ]] && one $p $what good
        [ -n "${others// /}" ] && one $p $what $others
    done
done
