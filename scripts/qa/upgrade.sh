#!/bin/bash
# Run only inside the disposable offline test container with read-only mounts.
set -euo pipefail
test -f /.dockerenv && test "$PWD" = /packages || exit 2
old=${1:?previous SemVer}
new=${2:?new SemVer}
image="vortaLLum-$new-x86_64.AppImage"
sha256sum -c "$image.sha256"
guest() {
    runuser -u ubuntu -- env -i PATH=/usr/bin:/bin LANG=C.UTF-8 HOME=/home/ubuntu \
        GDK_BACKEND=x11 NO_AT_BRIDGE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 \
        LIBGL_ALWAYS_SOFTWARE=1 PYTHONDONTWRITEBYTECODE=1 \
        xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' dbus-run-session -- "$@"
}
for version in "$old" "$new" "$old" "$new"; do
    file="vortallum_${version}_amd64.deb"
    sha256sum -c "$file.sha256"
    dpkg -i "$file"
    test "$(/usr/bin/vortallum --version)" = "vortallum $version"
    dpkg -V vortallum
    guest python3 /qa.py /usr/bin/vortallum
done
dpkg --purge vortallum
test ! -e /usr/bin/vortallum
# Exercise standalone startup without the Debian package or /dev/fuse.
guest "/packages/$image" --appimage-extract-and-run --version
guest /bin/sh -ec 'cd "$HOME" && "$1" --appimage-extract >/dev/null && python3 /qa.py "$HOME/squashfs-root/AppRun"' sh "/packages/$image"
