#!/bin/bash
# desk.sh start fae|selkies|kasm|tiger cpu|gpu; desk.sh play video|gpuvideo|scroll|web|letter: runs in the container, as the person
# who owns the virtual desktop. Every product gets the same GNOME.
B=/tests; export PATH=$B/bin:/usr/bin:/bin XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus; cd; mkdir -p ~/.vnc
size=${SIZE:-1920x1080}
desktop(){ # what every product starts
  echo "export XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=ubuntu:GNOME GNOME_SHELL_SESSION_MODE=ubuntu DESKTOP_SESSION=ubuntu; unset WAYLAND_DISPLAY; exec /etc/X11/Xsession \"gnome-session --session=ubuntu\""; }
wait_shell(){ for i in $(seq 60); do pgrep -u $USER -x gnome-shell >/dev/null && sleep 5 && return; sleep .5; done; echo "no gnome-shell"; }
# Programs get the variables that the product gives to its desktop, as if someone had started them there.
into(){ local p; p=$(pgrep -u $USER -n -x gsd-xsettings || pgrep -u $USER -n -x gnome-shell); while IFS= read -r -d '' v; do case $v in DISPLAY=*|XAUTHORITY=*|DBUS_SESSION*|XDG_*|LIBGL*|GDK_*|__*|VGL*|LD_PRELOAD=*) export "$v";; esac; done < /proc/$p/environ; unset WAYLAND_DISPLAY; }
case $1 in
start)
  desktop > ~/desktop.sh
  # Their X servers can't draw with NVIDIA's driver by themselves. PLAIN=1 shows what they do without this help.
  vgl=; [ $3 = gpu ] && [ -z "$PLAIN" ] && vgl=1
  soft=; [ $3 = cpu ] && soft="env LIBGL_ALWAYS_SOFTWARE=1"
  case $2 in
  fae) $soft fae start 41 --size $size 2>&1; fae url 41 --browser > ~/link; fae url 41 > ~/link-app ;;
  tiger) (setsid $soft Xtigervnc :43 -geometry $size -depth 24 -SecurityTypes None -localhost=0 -rfbport 5943 -AlwaysShared ${RATE:+-FrameRate $RATE} > ~/x.log 2>&1 &)
     sleep 1; v=; [ $vgl ] && v="vglrun -d egl"; (DISPLAY=:43 setsid $soft $v bash ~/desktop.sh > ~/s.log 2>&1 &) ;;
  # Without this option, its page gets an empty list of encoders and stays with single images.
  kasm) nvenc=; [ $3 = gpu ] && nvenc="-VideoCodec h264_nvenc,h264"
     [ -f ~/kasm.pem ] || openssl req -x509 -newkey rsa:2048 -nodes -keyout ~/kasm.pem -out ~/kasm.crt -subj /CN=desk -days 9 2>/dev/null; cat ~/kasm.crt >> ~/kasm.pem
     (setsid $soft Xkasmvnc :42 -geometry $size -depth 24 -websocketPort 8442 -interface 0.0.0.0 -httpd /usr/share/kasmvnc/www -sslOnly 1 -cert ~/kasm.pem -key ~/kasm.pem -SecurityTypes None -DisableBasicAuth -publicIP 127.0.0.1 -AlwaysShared $nvenc $KASM > ~/x.log 2>&1 &)
     sleep 1; v=; [ $vgl ] && v="vglrun -d egl"
     (DISPLAY=:42 setsid $soft $v bash ~/desktop.sh > ~/s.log 2>&1 &) ;;
  selkies) v=; [ $vgl ] && v="vglrun -d egl "
     # As in its own container. On NVIDIA, waiting for the screen costs about two pictures of delay, its project says.
     export __GL_SYNC_TO_VBLANK=0
     (setsid $soft selkies session --session "${v}bash $HOME/desktop.sh" --host --public --https-port 8444 --enable-basic-auth=false $SELKIES > ~/x.log 2>&1 &) ;;
  esac; wait_shell; into; echo "display $DISPLAY"; gsettings set org.gnome.desktop.screensaver lock-enabled false; gsettings set org.gnome.desktop.session idle-delay 0; glxinfo 2>/dev/null | grep "OpenGL renderer" ;;
play)
  film=$B/video.mp4; [ $size = 3840x2160 ] && film=$B/video4k.mp4; [ "$RATE" ] && film=$B/video$RATE.mp4
  into; pkill -u $USER -x mpv; pkill -u $USER -f letter.py; pkill -u $USER soffice.bin; pkill -u $USER -x chrome; sleep .5
  case $2 in
  gpuvideo) (setsid mpv --fs --loop --no-audio --no-osc --osd-level=0 --vo=gpu $film > ~/mpv.log 2>&1 &) ;;
  video) # mpv takes a display above :9 for a remote one, and then sends each picture in strips. So the display gets a low number too.
     N=${DISPLAY#:}; N=${N%%.*}
     if [ $N -gt 9 ]; then L=$((N%10)); ln -sfn X$N /tmp/.X11-unix/X$L
       if [ -n "$XAUTHORITY" ]; then C=$(xauth -f $XAUTHORITY nlist | awk '{print $NF; exit}'); rm -f ~/low.auth; [ -n "$C" ] && xauth -f ~/low.auth add :$L . $C 2>/dev/null && export XAUTHORITY=$HOME/low.auth; fi
       export DISPLAY=:$L; fi
     (setsid mpv --fs --loop --no-audio --no-osc --osd-level=0 ${VO:---vo=x11 --video-sync=audio} $film > ~/mpv.log 2>&1 &) ;;
  web) (setsid google-chrome --no-first-run --no-default-browser-check --password-store=basic --start-maximized file://$B/long.html > ~/web.log 2>&1 &)
     sleep 5; xdotool mousemove 900 700 ;;
  letter|click|move) (setsid /usr/bin/python3 $B/letter.py $2 > ~/letter.log 2>&1 &) ;;
  scroll|menu|calc) kind=Writer file=report.odt; [ $2 = calc ] && kind=Calc file=table.ods
     (setsid soffice --norestore --nologo --${kind,,} $B/$file > ~/office.log 2>&1 &)
     for i in $(seq 60); do W=$(xdotool search --onlyvisible --name "${file%.*}.*$kind" 2>/dev/null | tail -1); [ -n "$W" ] && break; sleep .5; done; sleep 3
     wmctrl -r "${file%.*}" -b add,maximized_vert,maximized_horz; xdotool mousemove 900 700; sleep 1 ;;
  esac; sleep 3; [ "$(xdotool getdisplaygeometry)" = "${size/x/ }" ] || echo "The virtual desktop is $(xdotool getdisplaygeometry) and not $size, so the numbers are wrong" ;;
esac
