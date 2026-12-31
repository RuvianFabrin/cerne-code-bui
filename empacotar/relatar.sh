#!/bin/bash
# No GitHub, mostra na página da execução o fim do que deu errado, sem precisar abrir o registro inteiro.
[ -f registro.txt ] || exit 0
tr -d '\000\r' < registro.txt > limpo.txt
{ echo '```'; tail -n 150 limpo.txt; echo '```'; } >> "$GITHUB_STEP_SUMMARY"
erros=$(grep -nE '^(error|ERROR)|error( C[0-9]+|:)|FAILED|panicked at|undefined|unresolved|erro:' -A6 limpo.txt | cut -c1-300 | head -c 3000)
echo "::error::$( (echo "$erros"; echo '--- fim'; tail -n 12 limpo.txt | cut -c1-300) | sed 's/%/%25/g' | awk '{printf "%s%%0A", $0}')"
