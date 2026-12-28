#!/usr/bin/env bash
# Run in the disposable Docker image launched by install.sh only.
set -euo pipefail
[[ "$0" == /package/container.sh && -f /.dockerenv ]] || exit 2
cd /package
if [[ -f candidate.deb ]]; then
    ext=deb
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    installed() { dpkg-query -W -f='${Version}' nutriterm-desktop; }
    install_package() {
        apt-get install --no-install-recommends -qq -y "./$1.deb" >/tmp/log 2>&1 || {
            tail -20 /tmp/log; exit 1
        }
        test "$(installed)" = "$(dpkg-deb -f "$1.deb" Version)"
    }
else
    ext=rpm
    installed() { rpm -q nutriterm-desktop; }
    install_package() {
        dnf -q --setopt=install_weak_deps=False "$2" -y "./$1.rpm" >/tmp/log 2>&1 || {
            tail -20 /tmp/log; exit 1
        }
        test "$(installed)" = "$(rpm -qp "$1.rpm")"
    }
fi
if [[ -f previous.$ext ]]; then
    install_package previous install
    old=$(installed)
    echo "Installed $old"
    /usr/bin/nutriterm-desktop --version
    install_package candidate upgrade
    test "$old" != "$(installed)"
else
    install_package candidate install
fi
echo "Installed $(installed)"
test ! -e /usr/bin/nutriterm
grep -qx 'Name=Nutriterm' /usr/share/applications/nutriterm-desktop.desktop
/usr/bin/nutriterm-desktop --version
# File pickers fall back to this executable if the desktop lacks a portal.
command -v zenity
# Open the window, click and type in the page, then read the diary it saved.
if [[ $ext == deb ]]; then
    apt-get install --no-install-recommends -qq -y python3 xvfb xauth dbus webkit2gtk-driver >/tmp/log 2>&1
else
    dnf -q --setopt=install_weak_deps=False install -y python3 xorg-x11-server-Xvfb xauth dbus-daemon \
        util-linux /usr/bin/WebKitWebDriver >/tmp/log 2>&1
fi || { tail -20 /tmp/log; exit 1; }
useradd -m tester
install -o tester -m 600 quit.py /home/tester/
runuser -u tester -- env HOME=/home/tester dbus-run-session -- xvfb-run -a \
    python3 -B /home/tester/quit.py /usr/bin/nutriterm-desktop
