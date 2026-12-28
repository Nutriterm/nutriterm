Name: nutriterm-desktop
Version: %{rc_version}
Release: 1
Summary: Offline nutrition tracking with optional self-hosted sync
License: AGPL-3.0-only
Requires: webkit2gtk4.1, gtk3, libsoup3, zenity

# Tauri already compiled, stripped and packaged this executable.
%global __os_install_post %{nil}
%global _build_id_links none
%global debug_package %{nil}

%description
Track nutrition offline or with an optional self-hosted server.

%install
mkdir -p %{buildroot}
cp -a %{source_root}/usr %{buildroot}/

%files
/usr/bin/nutriterm-desktop
/usr/lib/nutriterm-desktop
/usr/share/applications/nutriterm-desktop.desktop
/usr/share/icons/hicolor/*/apps/nutriterm-desktop.png
