#!/bin/sh
# Baixa e confere a biblioteca de voz já compilada. Uso: sherpa.sh <linux-x64|osx-arm64|osx-x64|win-x64> <pasta>
set -eu
VERSAO=$(sed -n 's/^sherpa-onnx = "=\(.*\)"/\1/p' "$(dirname "$0")/../Cargo.toml")
case $1 in
    linux-x64) FIM=static-lib; SHA=e1fdc5b67530e15741ef897fa5ffff297056f3bf0c6d829a27af9225a4c4b5a6 ;;
    osx-arm64) FIM=static-lib; SHA=9091bf160dc7fdacedbc906b212badf53c2993f4e5277a0e03998e96c31d60da ;;
    osx-x64) FIM=static-lib; SHA=a3f88da3e54c850a12d61431e73f8affcd1f13738b75b768847dd79541835b4b ;;
    win-x64) FIM=static-MT-Release-lib; SHA=56ffcf3c454c1f14f7bc9887286cc8143e7e542dc632804e1c447d5f8d534eaf ;;
    *) echo "sistema desconhecido: $1"; exit 1 ;;
esac
NOME=sherpa-onnx-v$VERSAO-$1-$FIM.tar.bz2
soma() { if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }
mkdir -p "$2"
if [ ! -f "$2/$NOME" ] || [ "$(soma "$2/$NOME")" != $SHA ]; then
    curl -fsSL --retry 3 -o "$2/$NOME" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$VERSAO/$NOME"
    [ "$(soma "$2/$NOME")" = $SHA ] || { rm "$2/$NOME"; echo "a biblioteca da voz não confere"; exit 1; }
fi
