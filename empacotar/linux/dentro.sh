# Roda dentro do contêiner, chamado por montar.sh.
cargo build --release --locked --offline -q
# sem os cabeçalhos do Wayland o BUI compila só para X11, sem avisar
grep -q BK_window_set_file_drop $(find /obra/alvo/release/build -name libbui_kit.a | head -1)

# a árvore instalada, igual em todos os formatos
A=/obra/arvore
rm -rf $A; mkdir -p $A/usr/bin $A/usr/share/applications $A/usr/share/icons/hicolor/scalable/apps $A/usr/share/icons/hicolor/512x512/apps $A/usr/share/doc/$NOME
strip -o $A/usr/bin/$NOME /obra/alvo/release/$NOME
cp empacotar/linux/$NOME.desktop $A/usr/share/applications/
cp empacotar/icone.svg $A/usr/share/icons/hicolor/scalable/apps/$NOME.svg
cp empacotar/icone.png $A/usr/share/icons/hicolor/512x512/apps/$NOME.png
cp LICENSE /obra/LICENCAS-DE-TERCEIROS.txt $A/usr/share/doc/$NOME/
find $A -type d -exec chmod 755 {} +; find $A -type f -exec chmod 644 {} +; chmod 755 $A/usr/bin/$NOME

# AppImage: o runtime e, logo depois, a árvore comprimida
D=/obra/AppDir
rm -rf $D; cp -r $A $D
ln -s usr/bin/$NOME $D/AppRun
cp empacotar/linux/$NOME.desktop $D/
cp empacotar/icone.png $D/$NOME.png
ln -s $NOME.png $D/.DirIcon
F="/saida/Cerne_Code_BUI-$VERSAO-x86_64.AppImage"
mksquashfs $D /obra/imagem -root-owned -noappend -comp zstd -Xcompression-level 19 -b 256K -quiet -no-progress
cat /obra/runtime /obra/imagem > "$F"; chmod 755 "$F"; rm /obra/imagem

# .deb, para Debian, Ubuntu e Mint
P=/obra/deb
rm -rf $P; cp -r $A $P; mkdir $P/DEBIAN
cat > $P/DEBIAN/control <<C
Package: $NOME
Version: $VERSAO
Architecture: amd64
Maintainer: Cerne Code <noreply@cerne.invalid>
Installed-Size: $(du -sk $A | cut -f1)
Depends: libc6 (>= 2.35), libstdc++6 (>= 12), libgcc-s1, libasound2, libdbus-1-3, libwayland-client0, libxkbcommon0
Recommends: libwayland-cursor0, libegl1, xdg-desktop-portal, xdg-utils, policykit-1 | pkexec
Section: devel
Priority: optional
Description: Agente de código local, com modelos locais e da web
 Cerne Code com interface nativa (BUI) e sessões em SQLite.
C
dpkg-deb --root-owner-group -Zxz --build $P "/saida/${NOME}_${VERSAO}_amd64.deb" > /dev/null

# .rpm, para Fedora e openSUSE: o rpmbuild descobre as bibliotecas pedidas, com nomes que valem nas duas
R=/obra/rpm
rm -rf $R; mkdir -p $R
rpmbuild -bb --quiet --define "_topdir $R" --define "arvore $A" --define "versao $VERSAO" --define "_binary_payload w19.zstdio" --buildroot $R/raiz empacotar/linux/$NOME.spec
cp $R/RPMS/x86_64/*.rpm /saida/
