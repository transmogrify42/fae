#!/bin/bash
# one.sh gnome|kde SIZE "VIEWS" "WHAT": a desktop and its viewer on one computer, as the person who uses it, without sudo.
# VIEWS: app web decode. WHAT: video video4k scroll letter. Results in ~/fae-tests/results.txt.
# Only touches what it starts: programs are found by the variables of the test desktop (41) and of the test screen (:97).
cd ~/fae-tests || exit 1; T=$PWD; export PATH=$T/bin:$PATH; k=$1 size=$2; label=${LABEL:-$k}; [ $size = 3840x2160 ] && export SCALE=2
R=~/.local/state/fae/$(uname -n)/41/run
v(){ env -u WAYLAND_DISPLAY -u XAUTHORITY DISPLAY=:97 "$@"; }
with(){ local q; for q in $(pgrep -u $(id -u) "$2"); do { tr '\0' '\n' </proc/$q/environ; } 2>/dev/null | grep -qE "$1" && echo $q; done; } # with VARIABLE PROGRAM
inside(){ with "^DBUS_SESSION_BUS_ADDRESS=unix:path=$R/" "$1"; }
end(){ local p="$*"; [ -n "$p" ] && kill $p 2>/dev/null; }
clean(){ rm -f scrolling; end $(with '^DISPLAY=:97$' 'fae|chrome|openbox|viewer|xdotool|probe'); sleep .5; end $(pgrep -u $(id -u) -f '^Xvfb :97 '); }
say(){ echo "$*" | tee -a results.txt; }
trap 'clean; fae stop 41 >/dev/null 2>&1; [ -e desktop.before ] && mv desktop.before ~/.config/fae/desktop || rm -f ~/.config/fae/desktop' EXIT
fae stop 41 >/dev/null 2>&1; clean; mkdir -p ~/.config/fae; [ -e ~/.config/fae/desktop ] && cp ~/.config/fae/desktop desktop.before
[ $k = kde ] && echo plasma > ~/.config/fae/desktop || echo ubuntu > ~/.config/fae/desktop
(setsid Xvfb :97 -screen 0 ${size}x24 >/dev/null 2>&1 &); rm -f env; sleep 1; (v setsid openbox >/dev/null 2>&1 &)
env ${NV:-} fae start 41 --size $size 2>&1 | tail -3; for i in $(seq 40); do g=$(inside '^gnome-shell$' | head -1); [ $k = kde ] && g=$(pgrep -x kwin_wayland -P "$(inside '^kwin_wayland_wr' | head -1)"); [ -n "$g" ] && break; sleep .5; done
for i in $(seq 40); do for q in $(inside 'gsd-|gjs|plasmashell|xdg-desktop-por'); do tr '\0' '\n' </proc/$q/environ | grep -E '^(WAYLAND_DISPLAY|DISPLAY|DBUS_SESSION_BUS_ADDRESS|XDG_RUNTIME_DIR|XAUTHORITY|XDG_CURRENT_DESKTOP|GDK_[A-Z_]*)=' > env; grep -q ^WAYLAND_DISPLAY env && grep -q ^DISPLAY env && break 2; done; sleep .5; done
grep -q ^WAYLAND_DISPLAY env || { echo "the desktop has no programs yet"; exit 1; }
i(){ env -u DISPLAY -u WAYLAND_DISPLAY -u XAUTHORITY $(cat env) "$@"; }
sleep 4; f=$(pgrep -u $(id -u) -f 'fae serve-desktop.* 41( |$)|fae serve-desktop$' | head -1); [ -n "$f" ] || f=$(pgrep -u $(id -u) -f 'fae serve-desktop' | tail -1); [ $k = gnome ] && i gsettings set org.gnome.desktop.session idle-delay 0
echo "$label $size compositor $g fae $f $(tr '\n' ' ' < env | grep -o '[A-Z_]*DISPLAY=[^ ]*' | tr '\n' ' ')"
show(){ local n=; clean_view; [ $1 = web ] && n=--browser; link=$(fae url 41 $n | tail -1); case $1 in
  app) v setsid fae connect "$link" > app.log 2>&1 & w=$!; for i in $(seq 40); do id=$(v wmctrl -l | awk '{print $1; exit}'); [ -n "$id" ] && break; sleep .25; done; sleep 1; v wmctrl -i -r "$id" -b add,fullscreen ;;
  web) local h=${link#*//}; h=${h%%/*}; pin=$(openssl s_client -connect $h -servername ${h%:*} </dev/null 2>/dev/null | openssl x509 -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64)
    P=$(mktemp -d $T/chrome.XXXX); mkdir $P/Default; echo '{"profile":{"default_content_setting_values":{"clipboard":1,"notifications":2,"media_stream_mic":2,"media_stream_camera":2,"local_fonts":2}}}' > $P/Default/Preferences
    v setsid google-chrome --user-data-dir=$P --no-first-run --no-default-browser-check --disable-infobars --no-proxy-server --ignore-certificate-errors-spki-list=$pin --kiosk --window-size=${size/x/,} --window-position=0,0 "$link" > chrome.log 2>&1 & w=$!; sleep 5 ;;
  esac; sleep 3; v xdotool mousemove 960 700; }
clean_view(){ rm -f scrolling; end $(with '^DISPLAY=:97$' 'fae|chrome|viewer'); sleep 1; rm -rf $T/chrome.????; }
play(){ end $(inside 'mpv|soffice|oosplash'); end $(inside python3); sleep 1; case $1 in
  video|video4k) i setsid mpv --fs --loop --no-audio --no-osc --osd-level=0 ${VO:---vo=gpu --gpu-context=wayland} --hwdec=${HW:-nvdec} $1.mp4 > mpv.log 2>&1 & ;;
  letter) i setsid /usr/bin/python3 letter.py > letter.log 2>&1 & ;;
  scroll) i setsid soffice -env:UserInstallation=file://$T/office --norestore --nologo --writer $T/report.odt > office.log 2>&1 & sleep 7 ;; esac; sleep 3; }
rate(){ cat /sys/class/net/lo/statistics/tx_bytes; }
for x in $4; do play $x; for c in $3; do [ $c = decode ] && { clean_view; link=$(fae url 41 | tail -1); } || show $c
  s=8; case $x in letter|scroll) v xdotool mousemove 960 700 click 1; sleep 1;; esac
  [ $x = scroll ] && { touch scrolling; (while [ -e scrolling ]; do for b in 5 4; do v xdotool click --repeat 240 --delay 16 $b; done; done) & }
  a=$(rate); t=$(date +%s.%N); [ $c = decode ] && python3 use.py $s fae=$f ${g:+$k=$g} > ua & [ $c = decode ] || python3 use.py $s fae=$f $k=$g viewer=$w+ > ua & u=$!
  case $c.$x in decode.*) m=$(printf 'wait 500\nwait 7000\n' | timeout 20 viewer "$link" 2>&1 | grep per.second | tail -1);;
  *.letter) m=$(v timeout 30 ./probe keys 40 | sed -E 's/slow key [0-9]+: [0-9]+ ms, //g');; *.scroll) m=$(v ./probe scroll $s);; *) m=$(v ./probe video $s);; esac
  sleep 1; wait $u; say "$label|$size|$c|$x|$m|$(echo $a $(rate) $t $(date +%s.%N) | awk '{printf "%.1f Mbit/s",($2-$1)*8/1e6/($4-$3)}')|$(cat ua)"; rm -f scrolling
  [ $c = decode ] || v import -window root -resize 960x -quality 60 s-$label-$size-$c-$x.jpg
  [ -n "$QUALITY" ] && [ $x = video ] && [ $c = app ] && { v ./probe pictures 6 > pics; say "$label|$size|quality|$(python3 quality.py pics)"; rm -f pics; }
done; done; clean_view; play nothing
grep -iE "gpu|nvenc|encod|copy|panic|error" $R/../log | tail -8 | cut -c1-200
