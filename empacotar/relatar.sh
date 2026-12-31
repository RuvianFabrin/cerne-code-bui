#!/bin/bash
# No GitHub, mostra na página da execução o que deu errado, sem precisar abrir o registro inteiro.
[ -f registro.txt ] || exit 0
tr -d '\000\r' < registro.txt > limpo.txt
{ echo '```'; tail -n 150 limpo.txt; echo '```'; } >> "$GITHUB_STEP_SUMMARY"
anotar() { [ ! -s "$1" ] || echo "::error::$(sed 's/%/%25/g' "$1" | awk '{printf "%s%%0A", $0}')"; }
if grep -q 'panicked at' limpo.txt; then
    grep -A9 'panicked at' limpo.txt | grep -v 'RUST_BACKTRACE\|^--$\|^$\|^---- ' | cut -c1-400 > erros.txt
else
    grep -nE '^(error|ERROR)|error( C[0-9]+|:)|undefined|unresolved|erro:' -A6 limpo.txt | cut -c1-300 | head -n 60 > erros.txt
fi
# cada aviso tem um tamanho máximo, e cabem dez por etapa
split -C 3500 -d erros.txt parte.
for p in $(ls parte.* | head -n 8); do anotar "$p"; done
tail -n 12 limpo.txt | cut -c1-300 > fim.txt; anotar fim.txt
