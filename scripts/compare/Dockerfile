# The computer with the virtual desktop, for scripts/compare/run.sh. Selkies, KasmVNC and TigerVNC don't all run on newer Ubuntus.
FROM ubuntu:24.04
ARG http_proxy
ARG https_proxy
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -q && apt-get install -y -q systemd systemd-sysv dbus-user-session ubuntu-session gnome-shell gnome-terminal \
    gnome-control-center gnome-settings-daemon yaru-theme-gtk yaru-theme-icon yaru-theme-gnome-shell gnome-shell-extension-ubuntu-dock \
    tigervnc-standalone-server tigervnc-viewer mpv python3-tk xdotool wmctrl mesa-utils libreoffice-writer libreoffice-calc libreoffice-gtk3 xvfb xauth \
    x11-utils x11-xserver-utils curl openssl iproute2 procps libxtst6 && apt-get clean
RUN systemctl mask systemd-udevd gdm3 systemd-networkd-wait-online || true
# Selkies takes its certificate from ssl-cert. Fae needs the others for GNOME on Wayland.
RUN apt-get update -q && apt-get install -y -q ssl-cert pipewire wireplumber && apt-get clean && usermod -aG ssl-cert ubuntu
# For scrolling a web page.
RUN curl -fsSLo /tmp/chrome.deb https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb && apt-get update -q && \
    apt-get install -y -q /tmp/chrome.deb && rm /tmp/chrome.deb && apt-get clean
CMD ["/sbin/init"]
