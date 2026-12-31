#!/bin/sh
# Compila num Ubuntu 22.04 (podman) e monta em target/pacotes o AppImage, o .deb, o .rpm e o pacote do Arch.
set -eu
cd "$(dirname "$0")/../.."
RAIZ=$PWD
AQUI=$RAIZ/empacotar/linux
OBRA=$RAIZ/target/empacotar
SAIDA=$RAIZ/target/pacotes
NOME=cerne-code-bui
VERSAO=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# versão fixa e conferida do que faz o AppImage abrir sozinho
RUNTIME=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
RUNTIME_SHA=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
[ "$(uname -m)" = x86_64 ] || { echo "só x86_64 por enquanto"; exit 1; }
mkdir -p "$OBRA/alvo" "$SAIDA"

if ! echo "$RUNTIME_SHA  $OBRA/runtime" | sha256sum -c --status 2>/dev/null; then
    curl -fsSL -o "$OBRA/runtime" "$RUNTIME"
    echo "$RUNTIME_SHA  $OBRA/runtime" | sha256sum -c --status || { rm "$OBRA/runtime"; echo "o runtime do AppImage não confere"; exit 1; }
fi

# as bibliotecas da voz já compiladas: o contêiner não tem internet para o sherpa-onnx baixá-las
sh empacotar/sherpa.sh linux-x64 "$OBRA/sherpa"

cargo fetch -q --locked --target x86_64-unknown-linux-gnu
cargo metadata --format-version 1 --locked --offline --filter-platform x86_64-unknown-linux-gnu | python3 empacotar/licencas.py "$RAIZ" > "$OBRA/LICENCAS-DE-TERCEIROS.txt"
podman build -q -t $NOME-obra -f "$AQUI/Containerfile" "$AQUI" > /dev/null

# os caminhos de dentro do contêiner são neutros: nada do computador de quem monta vai no programa
RUST=$(rustc --print sysroot)
CMAKE=$(dirname "$(dirname "$(readlink -f "$(command -v cmake)")")")
podman run --rm --network none --security-opt label=disable \
    -v "$RAIZ:/projeto:ro" -v "$OBRA:/obra" -v "$SAIDA:/saida" \
    -v "$RUST:/rust:ro" -v "$CMAKE:/cmake:ro" -v "${CARGO_HOME:-$HOME/.cargo}/registry:/cargo/registry" \
    -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/obra/alvo -e PATH=/rust/bin:/cmake/bin:/usr/bin:/bin \
    -e SHERPA_ONNX_ARCHIVE_DIR=/obra/sherpa -e WHISPER_DONT_GENERATE_BINDINGS=1 \
    -e NOME=$NOME -e VERSAO="$VERSAO" -w /projeto $NOME-obra sh -eu empacotar/linux/dentro.sh

rm -rf "$OBRA/arch"; mkdir -p "$OBRA/arch"
sed "s/@VERSAO@/$VERSAO/" "$AQUI/PKGBUILD" > "$OBRA/arch/PKGBUILD"
if command -v makepkg > /dev/null; then
    (cd "$OBRA/arch" && ARVORE="$OBRA/arvore" PKGDEST="$SAIDA" PKGEXT=.pkg.tar.zst makepkg -f --nodeps > makepkg.log 2>&1) || { cat "$OBRA/arch/makepkg.log"; exit 1; }
else
    # fora do Arch, num contêiner dele; o makepkg não aceita rodar como root
    podman run --rm --network none --security-opt label=disable -v "$OBRA:/obra:ro" -v "$SAIDA:/saida" docker.io/library/archlinux:base-devel sh -euc \
        'useradd -m obra; cp /obra/arch/PKGBUILD /home/obra/; chown -R obra /home/obra; su obra -c "cd && ARVORE=/obra/arvore PKGEXT=.pkg.tar.zst makepkg --nodeps"; cp /home/obra/*.pkg.tar.zst /saida/'
fi
(cd "$SAIDA" && ls -lh)
