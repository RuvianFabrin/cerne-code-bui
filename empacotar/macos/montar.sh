#!/bin/sh
# Monta em target/pacotes o .dmg para o processador deste Mac (Apple ou Intel).
set -eu
cd "$(dirname "$0")/../.."
VERSAO=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case $(uname -m) in arm64) ARQ=arm64 ;; *) ARQ=x64 ;; esac
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-11.0}
OBRA=target/empacotar-mac
SAIDA=target/pacotes
APP="$OBRA/dmg/Cerne Code BUI.app"
DMG=$SAIDA/cerne-code-bui-$VERSAO-macos-$ARQ.dmg

cargo build --release --locked

rm -rf $OBRA; mkdir -p $SAIDA "$APP/Contents/MacOS" "$APP/Contents/Resources" $OBRA/icone.iconset
cp target/release/cerne-code-bui "$APP/Contents/MacOS/"
strip -x "$APP/Contents/MacOS/cerne-code-bui"
cp LICENSE "$APP/Contents/Resources/"
sed "s/@VERSAO@/$VERSAO/; s/@MINIMO@/$MACOSX_DEPLOYMENT_TARGET/" empacotar/macos/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
for n in 16 32 128 256; do
    sips -z $n $n empacotar/icone.png --out $OBRA/icone.iconset/icon_${n}x$n.png > /dev/null
    sips -z $((n * 2)) $((n * 2)) empacotar/icone.png --out $OBRA/icone.iconset/icon_${n}x$n@2x.png > /dev/null
done
iconutil -c icns -o "$APP/Contents/Resources/icone.icns" $OBRA/icone.iconset
# sem certificado da Apple: a assinatura local é a mínima para abrir nos Macs com processador da Apple
xattr -cr "$APP"
codesign --force --sign - "$APP"
codesign --verify --strict "$APP"

ln -s /Applications $OBRA/dmg/Applications
# o hdiutil às vezes diz que o disco está ocupado
for i in 1 2 3 4 5; do
    hdiutil create -srcfolder $OBRA/dmg -volname "Cerne Code BUI" -fs HFS+ -format UDZO -ov "$DMG" && break
    [ $i -lt 5 ] || exit 1
    sleep $((i * 5))
done
ls -lh $SAIDA
