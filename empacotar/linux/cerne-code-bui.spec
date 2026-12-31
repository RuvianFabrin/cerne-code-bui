# Fedora, openSUSE e parecidas. Usado por dentro.sh, que já deixou a árvore pronta em "arvore".
Name: cerne-code-bui
Version: %{versao}
Release: 1
Summary: Agente de código local, com modelos locais e da web
License: GPL-3.0-or-later
URL: https://github.com/RuvianFabrin/cerne-code-bui
# o app só pede estas bibliotecas quando roda, e o rpmbuild não as acha no programa
Requires: hicolor-icon-theme
Recommends: xdg-desktop-portal, xdg-utils, polkit
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

%description
Cerne Code com interface nativa (BUI) e sessões em SQLite.

%install
cp -r %{arvore}/usr %{buildroot}/

%files
/usr/bin/cerne-code-bui
/usr/share/applications/cerne-code-bui.desktop
/usr/share/icons/hicolor/scalable/apps/cerne-code-bui.svg
/usr/share/icons/hicolor/512x512/apps/cerne-code-bui.png
%doc /usr/share/doc/cerne-code-bui
