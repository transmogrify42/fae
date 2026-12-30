#!/bin/bash
# view.sh app|fae|selkies|kasm|tiger HOST LINK: shows the virtual desktop over the whole test screen :98. Without a product, it ends the viewer.
export DISPLAY=:98 PATH=~/fae-tests/bin:$PATH; unset WAYLAND_DISPLAY XAUTHORITY; cd ~/fae-tests
# Only what this has started.
for p in $(pgrep -u $(id -u) "fae|chrome|xtigervncviewer"); do { tr '\0' '\n' < /proc/$p/environ; } 2>/dev/null | grep -qx FAE_COMPARE=1 && kill $p 2>/dev/null; done
# Newer versions of Chrome overwrite their variables, but have a folder of their own.
pkill -u $(id -u) -f -- "--user-data-dir=$HOME/fae-tests/viewer-profile\."
sleep .7
export FAE_COMPARE=1; rm -rf ~/fae-tests/viewer-profile.*; [ -n "$1" ] || exit 0
pgrep -f "^Xvfb :98 " >/dev/null || { (setsid Xvfb :98 -screen 0 1920x1080x24 >/dev/null 2>&1 &); sleep 1; }
# Without it, nothing fills the screen, and all numbers are wrong.
wmctrl -m >/dev/null 2>&1 || { (setsid openbox >/dev/null 2>&1 &); sleep 1; }
page(){ local port=$1 link=$2 pin; pin=$(openssl s_client -connect $H:$port -servername $H </dev/null 2>/dev/null | openssl x509 -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64)
  P=$(mktemp -d ~/fae-tests/viewer-profile.XXXX); mkdir $P/Default; echo '{"profile":{"default_content_setting_values":{"clipboard":1,"notifications":2,"media_stream_mic":2,"media_stream_camera":2,"local_fonts":2}}}' > $P/Default/Preferences; (setsid google-chrome --user-data-dir=$P --no-first-run --no-default-browser-check --disable-infobars --no-proxy-server --ignore-certificate-errors-spki-list=$pin --ozone-platform=x11 --kiosk --window-size=1920,1080 --window-position=0,0 --autoplay-policy=no-user-gesture-required "$link" > chrome.log 2>&1 &); }
full(){ local w; for i in $(seq 40); do w=$(wmctrl -l | awk '{print $1; exit}'); [ -n "$w" ] && break; sleep .25; done; sleep 1; wmctrl -i -r "$w" -b add,fullscreen; }
H=$2
case $1 in
fae) page 8041 "$3" ;;
app) (setsid fae connect "$3" > app.log 2>&1 &); full ;;
kasm) page 8442 "https://$H:8442/vnc.html?autoconnect=1&resize=remote&show_control_bar=0#video_quality=4" ;;
selkies) page 8444 "https://$H:8444/" ;;
tiger) (setsid xtigervncviewer -FullScreen -RemoteResize=1 -SecurityTypes None $H::5943 > tiger.log 2>&1 &) ;;
esac; sleep ${WAIT:-6}; xdotool mousemove 960 700
[ "$(xdotool getwindowgeometry --shell "$(xdotool getactivewindow 2>/dev/null)" 2>/dev/null | grep -cE '^(X=0|Y=0|WIDTH=1920|HEIGHT=1080)$')" = 4 ] || echo "The viewer of $1 doesn't fill the screen, so its numbers are wrong"
