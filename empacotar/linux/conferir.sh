#!/bin/bash
# Instala cada pacote num contêiner limpo da distribuição dele e vê se o programa acha todas as bibliotecas.
set -eu
cd "$(dirname "$0")/../../target/pacotes"
REG=$(mktemp -d)
FILA=()
conferir() {
    podman run --rm --security-opt label=disable -v "$PWD:/p:ro" "$1" sh -euc "$2
        ! ldd /usr/bin/cerne-code-bui | grep 'not found'
        CERNE_BUI_DB=/tmp/c.db CERNE_BUI_ORIGEM=/nada cerne-code-bui conferir-pacote 2>&1 | grep 'comando desconhecido'" > "$REG/$3" 2>&1 &
    FILA+=("$!:$3")
}
APT='apt-get update -qq; DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends /p/*.deb > /dev/null'
conferir docker.io/library/ubuntu:22.04 "$APT" ubuntu
conferir docker.io/library/debian:stable "$APT" debian
conferir docker.io/library/fedora:latest 'dnf install -y -q --setopt=install_weak_deps=False /p/*.rpm > /dev/null' fedora
conferir docker.io/opensuse/tumbleweed 'zypper -q --non-interactive install --no-recommends --allow-unsigned-rpm /p/*.rpm > /dev/null' opensuse
conferir docker.io/library/archlinux:base 'pacman -Syu --noconfirm > /dev/null; pacman -U --noconfirm /p/*.pkg.tar.zst > /dev/null' arch
falhou=0
for f in "${FILA[@]}"; do
    if wait "${f%%:*}"; then echo "${f#*:}: ok"; else falhou=1; echo "erro: ${f#*:}"; tail -n 25 "$REG/${f#*:}"; fi
done
rm -r "$REG"
exit $falhou
