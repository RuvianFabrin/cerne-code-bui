# Plano do Cerne Code BUI

Prioridades definidas em 24/12/2026. Os caminhos são do Cerne Code atual (`src-tauri/src/`).

## Feito

- [x] Sessões em SQLite, uma linha por mensagem
- [x] Rolagem infinita: só as mensagens perto da tela ficam carregadas
- [x] Barra de rolagem arrastável e seta para a última mensagem
- [x] Markdown nas respostas e nas mensagens do usuário
- [x] LLM local e web, com streaming e escolha de modelo
- [x] Agente básico, modos manual e YOLO, comandos em segundo plano
- [x] Várias pastas por sessão, com o seletor do sistema
- [x] Compactação automática e manual, sem mexer no chat, com o resumo visível na tela
- [x] Temas claro e escuro, com a escolha salva, e as posições dos elementos do Cerne Code
- [x] Anexos: imagens, PDF, Word, LibreOffice, planilhas, apresentações, livros e texto, reconhecidos pelo conteúdo
- [x] Edição da memória geral e da memória da sessão
- [x] Fila de tarefas com memória da sessão, mantendo o histórico ou reiniciando o contexto a cada item
- [x] MCP: servidores locais e remotos, os 12 conectores do Cerne Code e o Playwright, escolhidos por sessão, com as chaves no cofre. Ficam de fora os vários perfis de navegador por sessão e o login por OAuth (que o Cerne Code também não tem)

## O mais importante

1. [x] Conectar com LLM local e web, como já é hoje (`providers/`)
2. [x] Agente básico com as ferramentas e o modo YOLO (`agent/mod.rs`, `agent/tools.rs`)
3. [x] Compactação de contexto (`agent/mod.rs`, `agent/compaction_prompt.md`)
4. [x] Ctx fixo: em blocos, deslizante e simples, com ajuste na tela (`agent/fixed_context.rs`)
5. [x] Tarefas com ctx fixo em blocos, **mantendo o histórico** (`agent/plain_queue.rs`)
6. [x] Mais de uma pasta permitida por sessão, com permissão por pasta, também numa sessão existente
7. [x] Anexos: imagem, PDF, Word e qualquer arquivo que dê para ler, sem depender da extensão (`attachments.rs`, `encoding.rs`)
8. [x] Editar a memória (a geral e a da sessão) num campo de várias linhas (`memory.rs`, `sessions.rs`)

## Regra

Os prompts são copiados **sem alteração** do Cerne Code: demoraram para ser refinados. Os que valem para a lista acima:

- `SYSTEM_PROMPT`, `FABLE_METHOD_PROMPT` e `DEFAULT_COMPACTION_PROMPT` (`agent/mod.rs`)
- `QUEUE_PROMPT`, `QUEUE_PROMPT_CTX_FIXO`, `MEMORY_PROMPT` e `MEMORY_PROMPT_CTX_FIXO` (`agent/plain_queue.rs`)
- `ROLLING_SUMMARY_PROMPT` (`agent/fixed_context.rs`)

## No final

- [x] Gerador de imagem (`media_providers.rs`, `agent/image_gen.rs`), sem o vídeo
- [x] Caixa de texto limpa: `+` e engrenagem (tarefas, memória, modo e imagem numa janela)
- [x] Arrastar arquivos do explorador para o app (Wayland; BUI corrigido em `vendor/`)
- [x] IN e OUT das ferramentas num cartão só
- [x] Visualização da conversa como no Cerne Code: passos com rótulo, tempo, arquivo e diff; lista de tarefas; tempo e tokens do turno; raciocínio; cores e cópia de código; marcadores; fonte, tamanhos e zoom
- [x] Pesquisa na internet, com os 8 buscadores do Cerne Code (`search.rs`, `agent/websearch.rs`)
- [x] Revisão de edições: o diff antes de gravar no Manual; aceitar ou desfazer depois, no YOLO
- [x] Prompt da compactação editável, começando com o do Cerne Code
- [x] Pastas e subpastas na lista de sessões (`folders.rs`): criar, renomear, excluir, mover pelo menu e arrastar
- [x] Renomear e excluir uma sessão, com confirmação
- [ ] Distribuição, com o ícone do Cerne Code (`cerne/src-tauri/icons`): em cada plataforma, um portátil e um instalado
  - [x] Linux: AppImage, `.deb`, `.rpm` e pacote do Arch, com ícone e atalho no menu (`mise run empacotar`)
  - [x] Workflow no GitHub (`.github/workflows/pacotes.yml`): testa e monta tudo a cada envio, e publica a versão numa etiqueta
  - [x] Windows (`.exe` portátil e instalador) e macOS (`.dmg` para Apple e Intel), montados e testados pelo GitHub
  - [ ] Usar o app de verdade no Windows e no macOS: janela, voz, cofre de chaves e atualização
  - [ ] Código-fonte no GitHub, da mesma versão e com a pasta `vendor/`; link no app e na página de download (GPL)
- [x] Menu `/`: agentes, skills, personas e programas, em `.md` no SQLite; os programas são JavaScript num motor embutido (QuickJS), no lugar do Python
- [x] Entrada e saída de voz: conversa, falar e executar, e ler o texto selecionado (Whisper e Piper no processador, baixados pelo app)

## Fora

- `context_economy`: Elastic License 2.0, incompatível com a GPL do BUI.

## A decidir

- [ ] Subagentes, verificador e analista
- [ ] Long Horizon e fila de tarefas dele
- [ ] SDD (quadros e fluxos)
- [ ] CLIs externas (Codex, Copilot, OpenCode)
- [ ] `computer_use` e navegador
- [ ] Backup das sessões por git
