#!/usr/bin/env bash
set -euo pipefail
trap 'echo "Package metadata check failed on line $LINENO" >&2' ERR
[[ "$0" == /input/normalize.sh && -f /.dockerenv ]] || exit 2
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install --no-install-recommends -y -qq rpm libarchive-tools >/tmp/packages.log
cd "$(mktemp -d)"
debs=(/input/*.deb)
rpms=(/input/*.rpm)
[[ ${#debs[@]} == 1 && ${#rpms[@]} == 1 ]]
semver=$(dpkg-deb -f "$debs" Version)
[[ $semver =~ ^([0-9]+\.[0-9]+\.[0-9]+)-rc\.([1-9][0-9]*)$ ]]
stable=${BASH_REMATCH[1]}
version="$stable~rc.${BASH_REMATCH[2]}"
[[ $(dpkg-deb -f "$debs" Package) == nutriterm-desktop ]]
[[ $(rpm -qp --qf '%{NAME}:%{VERSION}' "$rpms") == "nutriterm-desktop:$semver" ]]
dpkg --compare-versions "$version" lt "$stable"
[[ $(rpm --eval "%{lua:print(rpm.vercmp('$version','$stable'))}") == -1 ]]

deb=/output/nutriterm-desktop_${version}_amd64.deb
dpkg-deb -x "$debs" deb
mkdir deb/DEBIAN
dpkg-deb -f "$debs" | awk -v version="$version" '
  /^Version: / {print "Version: " version; next}
  /^Depends: / {
    n = split(substr($0,10), deps, /, */)
    printf "Depends: "
    for(i=1; i<=n; i++) if(!seen[deps[i]]++) {
      printf "%s%s", sep, deps[i]
      sep=", "
    }
    print ""
    next
  }
  {print}
' > deb/DEBIAN/control
dpkg-deb --ctrl-tarfile "$debs" | tar -xOf - --wildcards '*md5sums' > deb/DEBIAN/md5sums
dpkg-deb --build --root-owner-group deb "$deb"
dpkg-deb -x "$deb" deb-check
diff -r deb/usr deb-check/usr
dpkg-deb -f "$deb" Version
[[ $(dpkg-deb -f "$deb" Version) == "$version" ]]

mkdir rpm
bsdtar -xf "$rpms" -C rpm
rpmbuild --define "_topdir $PWD/build" --define "_rpmdir /output" \
    --define "_buildhost localhost" --define "source_root $PWD/rpm" \
    --define "rc_version $version" -bb /input/nutriterm.spec
mv /output/x86_64/*.rpm /output/
rmdir /output/x86_64
mkdir rpm-check
bsdtar -xf /output/*.rpm -C rpm-check
diff -r rpm/usr rpm-check/usr
[[ $(rpm -qp --qf '%{VERSION}' /output/*.rpm) == "$version" ]]
for exe in {deb,rpm}-check/usr/bin/nutriterm-desktop; do
    if LC_ALL=C grep -aEq '/home/[^/]+/|/Users/|\.home\.local|nutriterm-native\.|Sample diary|Packed lunch for the train' "$exe"; then
        echo "Unexpected build or sample marker" >&2
        exit 1
    fi
done
echo "Verified both $version payloads against originals and ordering before $stable."
