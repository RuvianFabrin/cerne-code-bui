# Manual do Cerne Code BUI

O agente do Cerne Code num app nativo feito com o [BUI](https://github.com/ppmpreetham/BUI) (interface
do Blender), sem webview, com as sessões em SQLite.

## Instalar no Linux

Só x86_64, em distribuições de 2022 para cá (glibc 2.35 ou mais nova):

- **Portátil**: `Cerne_Code_BUI-…-x86_64.AppImage`. Marque como executável e abra com dois cliques.
- **Debian, Ubuntu, Mint**: `cerne-code-bui_…_amd64.deb`, com `sudo apt install ./arquivo.deb`.
- **Fedora e openSUSE**: `cerne-code-bui-…x86_64.rpm`, com `sudo dnf install ./arquivo.rpm` ou
  `sudo zypper install --allow-unsigned-rpm ./arquivo.rpm`.
- **Arch**: `cerne-code-bui-…-x86_64.pkg.tar.zst`, com `sudo pacman -U arquivo`.

Os pacotes põem o app no menu, com ícone. As sessões ficam em `~/.local/share/cerne-code-bui` em todos os casos, e
não saem ao desinstalar.

Para montar todos em `target/pacotes`, com o podman:

```bash
mise run empacotar
```

A compilação é feita num Ubuntu 22.04 (`empacotar/linux/`). O pacote do Arch usa o `makepkg` daqui ou, onde não houver, um
contêiner do Arch. `bash empacotar/linux/conferir.sh` instala cada um numa distribuição limpa.

## Instalar no Windows e no macOS

**O app ainda não foi usado nesses sistemas**: os arquivos são compilados e testados só pelas máquinas do GitHub.

- **Windows**: `…-windows-x64-instalador.exe` (instala só para o seu usuário, sem administrador) ou `…-windows-x64.exe`, portátil.
  No aviso do SmartScreen: *Mais informações* → *Executar assim mesmo*.
- **macOS**: `…-macos-arm64.dmg` (chip da Apple) ou `…-macos-x64.dmg` (Intel). Arraste o app para Aplicativos. Na primeira vez:
  *Ajustes do Sistema* → *Privacidade e Segurança* → *Abrir Mesmo Assim*.

Os avisos aparecem porque os arquivos não têm certificado pago da Microsoft nem da Apple.

## Atualizações

Ao abrir, o app consulta a última versão publicada em
[RuvianFabrin/cerne-code-bui](https://github.com/RuvianFabrin/cerne-code-bui/releases). Se for mais nova, mostra o que mudou e
pergunta se quer baixar. Com o sim, baixa o pacote do mesmo formato do instalado, mostra o andamento, confere a soma SHA-256 e
instala; depois oferece reiniciar. “Agora não” deixa um lembrete no pé da lateral. Em **Configurações › Versão** dá para procurar
na hora ou desligar a consulta ao abrir.

| Instalado como | Como troca |
|---|---|
| AppImage | põe o arquivo novo no lugar do antigo |
| Pacote do Arch, Debian, Fedora ou openSUSE | o sistema pede a senha (`pkexec`) e instala com `pacman`, `apt-get`, `dnf` ou `zypper` |
| Windows, instalado ou portátil | muda o nome do antigo e põe o novo no lugar (ainda não testado no Windows) |
| App do macOS | copia o app de dentro do `.dmg` e troca pelo antigo (ainda não testado num Mac de verdade) |
| Compilado por você | só abre a página de versões |

Para publicar uma versão:

1. Aumente `version` no `Cargo.toml` e escreva as novidades em `NOVIDADES.md`: é o texto que o app mostra.
2. Faça o commit e envie. O GitHub testa e monta tudo (`.github/workflows/pacotes.yml`); os pacotes ficam 14 dias em *Actions*.
3. Com tudo verde, crie a etiqueta: `git tag v0.2.0 && git push origin v0.2.0`. O GitHub monta de novo e publica a *release* com
   todos os arquivos e o `SHA256SUMS.txt`. Se a etiqueta não bater com a versão do `Cargo.toml`, ele para.

Os nomes dos arquivos não podem mudar: é por eles que o app acha o pacote certo. Rascunhos e *pre-releases* não são oferecidos.

Para experimentar sem publicar, `CERNE_BUI_ATUALIZACOES=http://127.0.0.1:porta` troca o GitHub por um servidor local, que responde
em `/latest` como a API de *releases*, com os arquivos em `/download/<etiqueta>/<nome>`.

## Rodar

No **host**, não no distrobox (precisa de `gcc`, do `clang` e dos headers do X11 e do ALSA; no Arch, `base-devel clang libx11 alsa-lib`):

```bash
mise install
mise run dev
```

Na primeira vez, as sessões são importadas sozinhas. Para copiar de novo:

```bash
mise run importar
```

No **Windows** o app ainda não foi testado. Para compilar, instale o
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) com “Desenvolvimento para desktop com
C++”, o [LLVM](https://github.com/llvm/llvm-project/releases) (o `whisper-rs` usa a `libclang`) e o [Rust](https://rustup.rs).
Depois, na pasta do projeto, num “Developer PowerShell for VS”: `cargo run --release`. Os pacotes saem com
`empacotar/windows/montar.ps1` (precisa do Inno Setup 6) e, no macOS, com `empacotar/macos/montar.sh`.

Sessões que já continuaram neste app não são tocadas; as outras são substituídas. Os arquivos do Cerne
Code só são lidos. O banco fica em `~/.local/share/cerne-code-bui/cerne.db`.

## Pastas da lista

Servem só para organizar as sessões, em pastas e subpastas (dois níveis). Não têm relação com as pastas que o agente acessa.

- **+ Pasta**, no título da lista, cria uma pasta.
- **Arrastar** uma sessão até uma pasta a move. Soltar no título ou numa sessão sem pasta a tira da pasta. Esc cancela.
- **···** aparece ao passar o ponteiro, e o botão direito abre o mesmo menu. Na sessão: mover para uma pasta, existente ou nova, renomear e excluir. Na pasta: nova sessão
  dentro dela, nova subpasta, renomear e excluir.

Excluir uma sessão apaga a conversa inteira, sem volta, depois de confirmar. Os arquivos das suas pastas e as imagens geradas ficam. Se ela veio do Cerne
Code, a de lá continua, e a importação não a traz de novo.

Excluir uma pasta não apaga sessões: o que está dentro dela vai para fora das pastas. As pastas do Cerne Code vêm junto
na importação.

## Modelos

No topo ficam os seletores: o **tipo** (OpenRouter, llama.cpp, Ollama, LM Studio ou API da OpenAI), a **conexão**, só
nas que você criou, e o **modelo**. Escolher o modelo já vale para a sessão aberta. Com a lista aberta, digite para
filtrar.

Em **Configurações**, no pé da barra lateral, a aba **Conexões** guarda as chaves e o resto. As conexões vêm do Cerne
Code na primeira vez. Em **API da OpenAI** ficam as que você cria, com o nome que quiser, para qualquer servidor nesse
formato, e dá para editá-las e excluí-las. As chaves ficam no cofre do sistema, nunca no banco.

Uma conexão pode ter vários modelos. Os que o servidor lista entram sozinhos; no quadro de cada conexão dá para pôr
os que faltam e dar um contexto próprio a qualquer um. Com o servidor parado, o seletor mostra esses e os já usados.

## Anexos

O **+**, na caixa de texto, abre o seletor do sistema (vários arquivos de uma vez). Também dá para arrastar arquivos
do explorador e soltar em qualquer lugar da janela (no Linux, só em Wayland). Ctrl+V cola uma imagem
copiada. O formato vem do conteúdo, não da extensão:

- Imagens: PNG, JPEG, WebP, GIF, BMP, TIFF e outras. Vão ao modelo com no máximo 1280 px.
- Documentos: PDF, Word (`.docx`, `.doc`, `.rtf`), LibreOffice (`.odt`, `.ods`, `.odp`), `.xlsx`, `.xls`, `.pptx`
  e `.epub`. Até 12 figuras de um documento vão junto.
- Texto em qualquer codificação e com qualquer extensão.

Um documento de até 8 mil caracteres vai na própria mensagem. Um maior vira um `.md` em `anexos/`, ao lado do
banco, e o modelo o lê por partes, sem pedir permissão, mesmo numa sessão sem pasta. As imagens ficam no banco;
`cache/` só guarda cópias para a tela e pode ser apagada.

Ao anexar uma imagem, o app confere com o servidor se o modelo da sessão aceita imagens.

Não lê: arquivo com senha, `.ppt` antigo, `.doc` anterior ao Word 97, HEIC, e PDF digitalizado em fax (CCITT, JBIG2).

## Agentes, skills, personas e programas

Digite `/` na caixa de texto para abrir o menu; o que vem depois da barra filtra, as setas andam e o Enter escolhe. Para criar,
editar, importar um `.md` ou excluir: **Agentes e skills**, no pé da barra lateral. Tudo fica no banco, cada item como um `.md` inteiro.

- **Agente** e **persona** valem para a sessão, um por vez. O nome aparece ao lado da engrenagem, e o × o tira. Podem ser
  limitados a algumas ferramentas e skills.
- **Skill**: o modelo vê o nome e o “quando usar” de cada uma e lê o resto quando precisa. Ele também cria e melhora skills.
- **Programa**: JavaScript que o modelo escreve uma vez e reusa em qualquer sessão. Roda num motor embutido (QuickJS), sem
  Python nem Node. Lê e grava arquivos com as regras do modo da sessão, acessa só a internet pública e para em 2 minutos.

No modo Manual, criar ou mudar mostra antes o texto, e rodar um programa pede permissão. Na primeira abertura vêm quatro skills
de exemplo e as que você criou no Cerne Code. Não vêm os scripts Python nem os exemplos que pedem MCP ou subagentes.

## Gerador de imagem

Fica em **Imagem**, nas Configurações. Servem um servidor local no formato da
OpenAI (`/images/generations`), OpenRouter, OpenAI, Google, xAI e fal.ai. As chaves ficam no cofre do sistema, com
os mesmos nomes do Cerne Code, ou vêm de uma conexão que já existe.

- **Pelo modelo**: com um gerador configurado, ele ganha a ferramenta `generate_image`.
- **Direto**: com **Enviar direto ao gerador**, o texto vai ao gerador sem passar pelo modelo. Imagens anexadas são editadas
  (menos na fal.ai). O pedido e o resultado aparecem na conversa, mas o modelo não os recebe.

As imagens são salvas em `generated_images/`, na primeira pasta com escrita da sessão, ou em `imagens/`, ao lado
do banco. A conversa guarda uma cópia de até 1280 px. Clicar numa imagem a abre no programa do sistema.

A aba **Servidores** guarda os desta máquina: projetos Python com um `server.py`. O app os liga com `uv run uvicorn server:app`
e os desliga ao fechar. O que eles escrevem fica em `cache/servidor-*.log`.

## Revisão de edições

- **Manual**: antes de gravar, o app mostra o diff do arquivo, e você aceita ou rejeita.
- **YOLO**: o agente não para. As edições já estão nos arquivos e ficam numa lista acima da caixa de texto: **Revisar** mostra o
  diff de cada uma. **Aceitar** a tira da lista; **Rejeitar** a desfaz, mesmo que outra parte do arquivo tenha mudado depois.
  Se o mesmo trecho mudou de novo, o app não mexe no arquivo e pede para rejeitar antes a edição mais nova.

O modelo é avisado do que foi rejeitado. A lista fica no banco e guarda as 200 edições mais recentes de cada sessão. O que um
comando do terminal mudou não passa por ela.

## Pesquisa na internet

O modelo pesquisa (`web_search`) e lê páginas (`web_fetch`) quando precisa ou quando você pede, em qualquer sessão, com ou
sem pasta. No modo Manual, cada pesquisa espera a sua aprovação. **Pesquisa**, nas Configurações, escolhe o buscador:

- **Automático**: DuckDuckGo e, se vier pouco, Brave e Mojeek. Sem conta nem chave.
- **SearXNG**: uma instância sua.
- **Brave, Tavily, Serper, Exa, Google e Bing**: com chave de API, guardada no cofre do sistema com o mesmo nome do Cerne Code.

Onde já há uma chave, o campo mostra "✓ Chave guardada" e bolinhas no lugar dela (também em Conexões, Imagem e MCP). Se uma
pesquisa falhou antes na conversa, o próximo pedido leva um aviso ao modelo para ele tentar de novo.

Enquanto você não salva uma escolha aqui, vale a do Cerne Code. A leitura de páginas não acessa `localhost` nem a rede interna.

## Memória

**Memória**, na engrenagem da caixa de texto, abre as duas num campo de várias linhas:

- **Desta sessão**: vai inteira no prompt de sistema em todo turno e a compactação não a toca. Fica no banco.
- **Geral**: vale para todas as sessões. Fica no `MEMORY.md`, ao lado do banco. Acima de 6 mil caracteres, só o
  final vai ao modelo.

O modelo também grava nelas. Se uma mudar enquanto você edita, o app avisa em vez de gravar por cima. O texto não
salvo continua no campo ao fechar o painel ou trocar de sessão, até o app ser fechado.

## Conversa

A tela segue o Cerne Code, com as mesmas distâncias entre os blocos:

- Cada ferramenta é uma linha com o nome do que ela fez, o tempo, o arquivo e as linhas mudadas. Clicar abre a
  entrada e a saída, ou o diff colorido nas edições. Os comandos já mostram o IN e o OUT, com 4 linhas de cada.
- A lista de tarefas do modelo (`todo_list`) aparece num cartão.
- A resposta aparece inteira. Uma mensagem sua com mais de 3 linhas ganha **Mostrar mais**.
- Os blocos de código têm cores e o botão **Copiar**. Endereços soltos viram links.
- No fim de cada turno ficam o tempo e os tokens. Enquanto o modelo raciocina, o fim do raciocínio aparece acima da
  caixa de texto.
- Os traços à esquerda são as suas mensagens: passe o mouse para ver o começo e clique para ir até ela.

**Aparência**, nas Configurações, muda a fonte, o tamanho das letras da conversa e da caixa de texto, e o zoom, que só
vale ao reabrir o app (Wayland).

## Voz

O microfone, ao lado da caixa de texto, liga a voz com qualquer modelo que o Cerne já usa. Na primeira vez ele abre
**Configurações › Voz**, com o botão que baixa tudo (258 MB no tamanho médio: Whisper, a voz do Piper e o detector de fala). Não é
preciso instalar mais nada, e o áudio não sai do computador. A faixa acima da caixa de texto mostra o que está acontecendo e
tem os dois modos:

- **Conversa**: você fala, ele responde falando. Falar por cima interrompe. Num servidor deste computador, a sessão que
  não tem um nível de raciocínio definido responde sem raciocinar, para não haver espera.
- **Falar e executar**: você fala, ele executa, e a resposta fica escrita. **Ouvir resposta** a lê. Enquanto o agente
  trabalha, o que o microfone ouve é ignorado, menos quando ele fez uma pergunta.

**Parar de falar** cala a resposta e **Desligar voz** solta o microfone. O que se fala entra na sessão aberta como mensagem
comum, então dá para alternar entre falar e escrever; o que estava escrito na caixa continua lá. Permissões só são dadas na
tela: uma palavra mal entendida não autoriza nada. Blocos de código não são lidos.

Selecionar um texto da conversa com o mouse mostra um alto-falante, que lê o trecho.

**Captação do microfone**, na mesma aba, tem um corte de volume para ignorar quem fala longe: vozes abaixo dele não contam.
**Testar o microfone** mostra o volume ao vivo e o que foi entendido, sem mandar nada para a conversa. Uma voz tão alta quanto
a sua, ou que fale ao mesmo tempo que você, ainda passa.

**Espera depois do silêncio** diz quanto tempo calado encerra a frase, de 0,4 a 3 s, à parte para cada modo (0,6 s na conversa e
1,2 s em falar e executar, se você não mudar).

O **tamanho do Whisper** é escolhido na mesma aba e muda diretamente a espera: ele transcreve a frase antes de o modelo
responder. Medido num Ryzen 5 5600GT, com 6 frases sintéticas (72 palavras):

| Nível | Modelo | Download | Frase curta | Palavras erradas |
|---|---|---|---|---|
| Baixo | `base` | 60 MB | 0,1 s | 12 |
| Médio (padrão) | `small` | 191 MB | 0,4 s | 8 |
| Alto | `medium` | 540 MB | 1,3 s | 6 |

O **idioma da conversa**, também nessa aba, muda junto o que o Whisper espera ouvir, a voz do Piper, o que o app fala por conta
própria e o idioma da resposta por voz. O idioma das telas é outra escolha, na aba Aparência; quem ainda não
escolheu o da voz começa com o das telas. Só a voz escolhida é baixada; o Whisper serve a todos:

| Idioma | Voz | Download | Licença da gravação |
|---|---|---|---|
| Português (Brasil) | Faber | 68 MB | CC0 |
| Inglês (EUA) | LJSpeech, `high` | 116 MB | domínio público |
| Chinês | Chaowen | 61 MB | CC0 |
| Espanhol (Espanha) | DaveFX | 68 MB | CC0 |
| Alemão | Thorsten, `high` | 116 MB | CC0 |
| Italiano | Paola | 68 MB | CC0 |
| Francês | SIWIS, da Universidade de Edimburgo | 68 MB | CC BY 4.0 |

As vozes `high` levam uns 0,2 s para cada segundo de fala, e as outras, 0,04 s (no mesmo Ryzen). A chinesa não fala palavras em
letras latinas, como nomes de arquivos: elas ficam só na tela.

A voz usa só o processador, que precisa ter AVX2. São usados o microfone e a saída de som padrão do sistema.

## Idioma das telas

Inglês, português do Brasil, espanhol e chinês, em **Configurações › Aparência**. Muda na hora e fica guardado. Uma instalação
nova abre em inglês; quem já usava o app antes de haver a escolha continua em português. As instruções internas que vão para o
modelo são em português em qualquer idioma, e ele responde no idioma em que se escreve.

## Tema

O app começa no tema escuro. **Usar tema claro**, no pé da barra lateral, troca na hora, e a escolha fica no
banco (tabela `preferencia`). As cores estão em `src/tema.rs`; um teste confere o contraste dos textos.

## Modos

Uma sessão nova começa como **chat**: sem pasta e no modo Manual. Escolher uma pasta, ao criar ou depois em **Pastas**,
a torna uma **sessão de código**, e só então o YOLO pode ser ligado. Tirar todas as pastas a devolve ao chat, no Manual.

- **Manual**: cada ferramenta espera a sua aprovação. Escrita só nas pastas da sessão.
- **YOLO**: faz sem perguntar, inclusive fora das pastas da sessão.

O botão **Pastas**, no topo, muda as pastas da sessão e a permissão de cada uma. A mudança vale na hora, mesmo
com o agente trabalhando; o modelo é avisado na mensagem seguinte. Os comandos rodam na primeira da lista.

Uma pasta marcada como somente leitura recusa `write_file` e `edit_file` nos dois modos, mas um comando
(`run_command`) não passa por essa verificação. **Parar** interrompe o turno e mata o comando em andamento.

## Contexto

O botão do ctx, na caixa de texto, escolhe o que fazer quando a conversa não cabe na janela do modelo:

- **Compactar quando encher**: o começo vira um resumo. **Compactar agora** faz isso na hora.
  O prompt do resumo é o do Cerne Code e pode ser trocado em **Compactação**, nas Configurações; vale para todas as sessões.
- **Ctx fixo em blocos**: corta um bloco do começo ao passar do limite, sem resumir.
- **Ctx fixo deslizante**: o modelo resume, depois de cada resposta, o que saiu da janela.
- **Ctx fixo simples**: corta o mais antigo a cada envio.

O chat continua inteiro no banco e na tela. O resumo fica à parte e aparece no mesmo painel.

## Tarefas

**Tarefas**, na engrenagem da caixa de texto, roda uma lista de um arquivo JSON (**Escolher arquivo…**), sem parar para perguntar (exige YOLO):

```json
{"tarefas": [{"id": 1, "descricao": "...", "status": "fazer"}]}
```

Cada item `fazer` vira um turno. O modelo confirma que terminou, o item passa a `testar` no próprio arquivo
e o que importa vai para a memória da sessão. Se o modelo não confirmar em 3 tentativas, a fila para nele.
O arquivo é relido a cada item, então dá para acrescentar tarefas com a fila rodando.

- **Manter o histórico entre as tarefas**: o modelo vê a conversa das anteriores, até onde couber. Com o ctx
  fixo em blocos, nada é compactado entre os itens; com "Compactar quando encher", compacta a cada item.
- **Reiniciar ctx na fila**: cada item começa sem a conversa dos anteriores.

A **memória da sessão** vai inteira no prompt de todo turno, fora do histórico. Com o ctx fixo, o modelo
pode gravar até 12.000 bytes nela.

| Variável | Efeito |
|---|---|
| `CERNE_BUI_DB` | outro arquivo de banco |
| `CERNE_BUI_ORIGEM` | outra pasta de sessões |
| `BUI_GPU=1` / `BUI_GPU=0` | desenha com OpenGL / na CPU |

## Testes

```bash
mise run test
```

Com `CERNE_BUI_DB` apontando para um banco, o teste da tela usa uma cópia dele; com
`CERNE_BUI_FOTOS=pasta`, guarda as imagens da tela. O agente é testado contra um servidor de mentira; com
um modelo de verdade:

```bash
CERNE_BUI_URL=http://127.0.0.1:8090/v1 CERNE_BUI_MODELO=qwen4-35b-a3b mise exec -- cargo test --release -- --ignored modelo --nocapture
```

Os testes de voz com som precisam dos modelos: `CERNE_BUI_VOZ=~/.local/share/cerne-code-bui/voz mise run test`. Dois só
rodam a pedido: `baixa_a_voz`, que usa a internet, e `escuta_de_verdade`, que abre o microfone.

O que falta fazer está em [PLANO.md](../PLANO.md).

## Servidores MCP

Programas de fora que dão ferramentas ao agente (`mcp__{servidor}__{ferramenta}`), num processo deste computador ou por HTTP com
token. Cadastre em **Configurações → MCP**, à mão ou por um conector pronto, e ligue em cada sessão na engrenagem, aba **MCP**:
nenhum vem ligado. Na primeira abertura vêm os do Cerne Code e o Playwright.

- As chaves e senhas ficam no cofre do sistema; o banco guarda só os nomes delas.
- Um servidor sobe quando uma sessão que o usa manda uma mensagem e sai da memória depois de 10 minutos parado.
- No modo Manual cada ferramenta pede permissão, como as outras.
- Aberto pelo menu do sistema, o app procura o comando também no `PATH` do seu terminal (mise, nvm).
- O Playwright não abre um Chrome em Flatpak; o app abre por ele, com um perfil próprio.

Os desenhos dos conectores são do Simple Icons (CC0).

## Memória

Só fica na memória o que a tela mostra. Da conversa, as mensagens perto da parte visível. Cada janela lê do banco o que usa ao
abrir e solta ao fechar, menos um texto que você escreveu e ainda não salvou (`soltar_o_que_fechou`, em `src/tela/ajustes.rs`).

## Código

- **Textos da tela**: ficam no código em português, dentro de `t!("…")`, de `tf!("… {campo}", …)` (como `format!`) ou, em tabelas
  `const`, de `fixo!("…")`. As traduções estão em `idiomas/en.json`, `es.json` e `zh.json`, com o texto em português como chave. A
  macro (`macros/`) as lê na compilação: se faltar uma ou ela perder um campo, o app não compila. Um texto novo precisa entrar nos
  três arquivos.
- `src/db.rs`: tabelas `session`, `message`, `task` e `peca`, e as consultas.
- `src/importar.rs`: JSON do Cerne Code para o banco.
- `src/janela.rs`: quais mensagens ficam carregadas (rolagem infinita).
- `src/chat.rs`: cada mensagem; `src/passo.rs`, a linha de uma ferramenta; `src/colorir.rs`, as cores do código.
- `src/aparencia.rs`: fonte, tamanhos e zoom; `src/tela/aparencia.rs`, o painel. As fontes de `fontes/` têm licença OFL.
- `src/markdown.rs`: Markdown para elementos do BUI.
- `src/tela.rs`: a janela; `src/tela/agente.rs` conduz os turnos e `src/tela/paineis.rs` e `src/tela/contexto.rs` têm os formulários.
- `src/agente/mod.rs`: o prompt e o laço do agente; `ferramentas.rs` e `segundo_plano.rs`, o que ele executa.
- `src/agente/contexto.rs`: a compactação e os modos do ctx fixo; `src/tela/compactacao.rs`, a edição do prompt.
- `src/anexos.rs`: tira texto e imagens dos arquivos; `src/tela/anexos.rs`, os anexos na caixa de texto.
- `src/provedor/imagem.rs`: as APIs de imagem; `src/agente/gerador.rs`, a geração e os servidores locais; `src/tela/gerador.rs`, o painel.
- `src/tela/ajustes.rs`: as janelas da engrenagem e das Configurações; `src/tela/arrastar.rs`, os arquivos soltos na janela.
- `vendor/blenderui-sys`: a parte em C do BUI 0.6.0 com o que ela não tem: arrastar arquivos, zoom, peso das
  fontes variáveis e tamanho da letra dos campos de várias linhas. A diferença está em
  `vendor/blenderui-sys.patch`; ao atualizar o BUI, aplique-a à versão nova.
- `src/tela/pastas.rs`: as pastas da sessão e a criação de sessões.
- `src/tela/escolher.rs`: a janela do sistema para escolher arquivo ou pasta (crate `rfd`; no Linux, pelo `xdg-desktop-portal`).
- `src/agente/fila.rs` e `src/agente/memoria_sessao.rs`: a fila de tarefas e a memória da sessão; o painel é `src/tela/fila.rs`.
- `src/biblioteca/`: o formato dos `.md` e os exemplos; `src/agente/biblioteca.rs`, o que o modelo vê e pode fazer com eles;
  `src/agente/programas.rs`, o motor de JavaScript; `src/tela/biblioteca.rs`, o menu `/` e a aba.
- `src/agente/memoria_geral.rs`: o `MEMORY.md`; `src/tela/memoria.rs`, o painel que edita as duas memórias.
- `src/agente/revisao.rs`: desfaz uma edição rejeitada; `src/tela/revisao.rs`, a lista com os diffs.
- `src/provedor/busca.rs`: os buscadores e a leitura de páginas; `src/tela/busca.rs`, a aba Pesquisa.
- `src/voz/`: `ouvido.rs` tira o eco, acha a fala e transcreve; `boca.rs` sintetiza e toca; `texto.rs` tira do Markdown o que se
  fala, frase por frase; `baixar.rs`, o download conferido; `idioma.rs`, os idiomas. `src/tela/voz.rs`: o botão, a faixa, o alto-falante e a aba.
  As opções de compilação que elas exigem, com o porquê, estão em `.cargo/config.toml`.
- `src/atualizar.rs`: procura, baixa e instala versões novas; a tela dela é `src/tela/atualizacao.rs`.
- `src/provedor/`: conversa com os servidores de modelos e conexões.
- `src/context.rs`, `src/encoding.rs`, `src/history.rs`: copiados do Cerne Code.

Licença: GPL-3.0-or-later, exigida pelo BUI.
