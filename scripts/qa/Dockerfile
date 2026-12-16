FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get -o Acquire::Retries=2 update && apt-get install -y --no-install-recommends libwebkit2gtk-4.1-0 libgtk-3-0t64 libjavascriptcoregtk-4.1-0 libayatana-appindicator3-1 fonts-dejavu-core xvfb xauth xdotool zenity dbus-x11 libgomp1 libgl1-mesa-dri python3 procps && mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix
