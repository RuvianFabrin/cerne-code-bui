<div align="center">

<img src="empacotar/icone.svg" width="96" alt="Cerne Code BUI">

# Cerne Code BUI

**A coding agent in a native desktop app. Local or cloud models, no webview.**

![Rust](https://img.shields.io/badge/Rust-2024-b7410e?logo=rust&logoColor=white)
![Linux](https://img.shields.io/badge/Linux-x86__64-1793d1?logo=linux&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-untested-lightgrey)
![macOS](https://img.shields.io/badge/macOS-untested-lightgrey?logo=apple&logoColor=white)
![License](https://img.shields.io/badge/license-GPL--3.0--or--later-4f46e5)

[English](#english) · [Português](#português) · [Download](https://github.com/RuvianFabrin/cerne-code-bui/releases)

<img src="docs/img/conversa.png" width="900" alt="A session in the dark theme: the agent read a file, edited it, ran the tests and explained the fix">

</div>

---

## English

Cerne Code BUI reads and edits your files, runs commands, searches the web and explains what it did. It is written in Rust with
[BUI](https://github.com/ppmpreetham/BUI) (Blender's UI toolkit), so there is no browser inside, and your sessions live in a
local SQLite database.

> The interface comes in English, Brazilian Portuguese, Spanish and Chinese: switch it in Settings › Appearance.

### Highlights

- **High performance**: the window is on screen in about 120 milliseconds, using under 60 MB of memory.<sup>1</sup>
- **Any model**: llama.cpp, Ollama, LM Studio, OpenRouter, or any server that speaks the OpenAI API.
- **You are in control**: in *Manual* mode every tool asks first. In *YOLO* mode the agent works on its own, and you can still
  accept or reject each edit afterwards.
- **Voice, fully local**: talk to any model. Whisper transcribes and Piper speaks, both on your CPU. Seven
  languages: Brazilian Portuguese, English, Chinese, Spanish, German, Italian and French.
- **Long conversations**: automatic compaction or a fixed context window, while the whole chat stays on screen.
- **Extensible**: MCP servers, agents, skills, personas, and small programs the model writes and reuses.
- **Task queue**: hand it a JSON list and it works through the items one by one.
- **Attachments**: images, PDF, Word, LibreOffice, spreadsheets, slides, e-books and plain text.
- **Built-in updates**: it tells you when there is a new version, shows the download progress and installs it.
- **Keys kept safe**: API keys go to your system's keyring, never to the database.

<sub>1. Median of 12 launches of the installed app on a Linux PC, with a small demo database.</sub>

### Screenshots

| Review each edit (light theme) | Local voice settings |
|:---:|:---:|
| <img src="docs/img/revisao.png" alt="Diff of an edit with the Reject and Accept buttons, in the light theme"> | <img src="docs/img/voz.png" alt="Voice settings: Whisper size, microphone cut-off and silence wait"> |

<div align="center">
<img src="docs/img/atualizacao.png" width="640" alt="Update window with a progress bar and the release notes">
<br><sub>Updating from inside the app. Screenshots use demo data.</sub>
</div>

### Install

Get the file for your system from [Releases](https://github.com/RuvianFabrin/cerne-code-bui/releases):

| System | File | How |
|---|---|---|
| Any Linux distribution | `Cerne_Code_BUI-…-x86_64.AppImage` | make it executable and open it |
| Debian, Ubuntu, Mint | `cerne-code-bui_…_amd64.deb` | `sudo apt install ./file.deb` |
| Fedora | `cerne-code-bui-…x86_64.rpm` | `sudo dnf install ./file.rpm` |
| openSUSE | `cerne-code-bui-…x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./file.rpm` |
| Arch | `cerne-code-bui-…-x86_64.pkg.tar.zst` | `sudo pacman -U file` |
| Windows (installer) ⚠️ | `cerne-code-bui-…-windows-x64-instalador.exe` | open it; no administrator needed |
| Windows (portable) ⚠️ | `cerne-code-bui-…-windows-x64.exe` | just open it |
| macOS, Apple chip ⚠️ | `cerne-code-bui-…-macos-arm64.dmg` | drag the app to Applications |
| macOS, Intel ⚠️ | `cerne-code-bui-…-macos-x64.dmg` | drag the app to Applications |

> ⚠️ **You can install it on Windows and macOS, but nobody has used the app on them yet.** GitHub builds these files
> automatically. If something breaks, please [open an issue](https://github.com/RuvianFabrin/cerne-code-bui/issues).
>
> They are not signed, so the system warns you the first time. On Windows: *More info* → *Run anyway*. On macOS:
> *System Settings* → *Privacy & Security* → *Open Anyway*.

Linux needs a distribution from 2022 onwards (glibc 2.35 or newer). On PCs, voice needs a CPU with AVX2.

### Build from source

You need [mise](https://mise.jdx.dev), `gcc`, `clang`, and the X11 and ALSA headers
(on Arch: `base-devel clang libx11 alsa-lib`).

```bash
git clone https://github.com/RuvianFabrin/cerne-code-bui.git
cd cerne-code-bui
mise install
mise run dev
```

`mise run test` runs the tests, and `mise run empacotar` builds the Linux packages (needs podman). For Windows and macOS, use
`empacotar/windows/montar.ps1` and `empacotar/macos/montar.sh`.

### Learn more

- [Full manual](docs/MANUAL.md) (in Portuguese): every feature, settings, code layout and how to publish a release.
- [Roadmap](PLANO.md) (in Portuguese).

### License

[GPL-3.0-or-later](LICENSE), as required by BUI.

---

## Português

O Cerne Code BUI lê e edita seus arquivos, roda comandos, pesquisa na internet e explica o que fez. É feito em Rust com o
[BUI](https://github.com/ppmpreetham/BUI) (a interface do Blender): não há navegador dentro dele, e as sessões ficam num banco
SQLite no seu computador.

> As telas vêm em inglês, português do Brasil, espanhol e chinês: a troca é em Settings › Appearance (Configurações › Aparência).

### Destaques

- **Alta performance**: a janela aparece em cerca de 120 milésimos de segundo, com menos de 60 MB de memória.<sup>1</sup>
- **Qualquer modelo**: llama.cpp, Ollama, LM Studio, OpenRouter ou qualquer servidor no formato da API da OpenAI.
- **Você no controle**: no modo *Manual*, cada ferramenta pede permissão. No *YOLO*, o agente trabalha sozinho, e você ainda
  aceita ou rejeita cada edição depois.
- **Voz 100% local**: converse com qualquer modelo. O Whisper transcreve e o Piper responde, os dois no processador. Sete idiomas:
  português do Brasil, inglês, chinês, espanhol, alemão, italiano e francês.
- **Conversas longas**: compactação automática ou contexto fixo, com o chat inteiro sempre na tela.
- **Extensível**: servidores MCP, agentes, skills, personas e pequenos programas que o modelo escreve e reusa.
- **Fila de tarefas**: entregue uma lista em JSON e ele faz um item por vez.
- **Anexos**: imagens, PDF, Word, LibreOffice, planilhas, apresentações, livros e texto.
- **Atualização por dentro do app**: avisa quando há versão nova, mostra o download andando e instala.
- **Chaves protegidas**: as chaves de API ficam no cofre do sistema, nunca no banco.

<sub>1. Mediana de 12 aberturas do app instalado num PC com Linux, com um banco pequeno de demonstração.</sub>

### Telas

| Revisão de cada edição (tema claro) | Ajustes da voz local |
|:---:|:---:|
| <img src="docs/img/revisao.png" alt="Diff de uma edição, com os botões Rejeitar e Aceitar, no tema claro"> | <img src="docs/img/voz.png" alt="Ajustes da voz: tamanho do Whisper, corte do microfone e espera do silêncio"> |

<div align="center">
<img src="docs/img/atualizacao.png" width="640" alt="Janela de atualização com a barra de progresso e as novidades">
<br><sub>Atualizando por dentro do app. Os prints usam dados de demonstração.</sub>
</div>

### Instalar

Baixe o arquivo do seu sistema em [Releases](https://github.com/RuvianFabrin/cerne-code-bui/releases):

| Sistema | Arquivo | Como |
|---|---|---|
| Qualquer distribuição Linux | `Cerne_Code_BUI-…-x86_64.AppImage` | marque como executável e abra |
| Debian, Ubuntu, Mint | `cerne-code-bui_…_amd64.deb` | `sudo apt install ./arquivo.deb` |
| Fedora | `cerne-code-bui-…x86_64.rpm` | `sudo dnf install ./arquivo.rpm` |
| openSUSE | `cerne-code-bui-…x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./arquivo.rpm` |
| Arch | `cerne-code-bui-…-x86_64.pkg.tar.zst` | `sudo pacman -U arquivo` |
| Windows (instalador) ⚠️ | `cerne-code-bui-…-windows-x64-instalador.exe` | abra; não precisa de administrador |
| Windows (portátil) ⚠️ | `cerne-code-bui-…-windows-x64.exe` | é só abrir |
| macOS, chip da Apple ⚠️ | `cerne-code-bui-…-macos-arm64.dmg` | arraste o app para Aplicativos |
| macOS, Intel ⚠️ | `cerne-code-bui-…-macos-x64.dmg` | arraste o app para Aplicativos |

> ⚠️ **Dá para instalar no Windows e no macOS, mas ninguém usou o app neles ainda.** O GitHub monta esses arquivos
> automaticamente. Se algo falhar, [abra uma issue](https://github.com/RuvianFabrin/cerne-code-bui/issues).
>
> Eles não têm assinatura, então o sistema avisa na primeira vez. No Windows: *Mais informações* → *Executar assim mesmo*. No
> macOS: *Ajustes do Sistema* → *Privacidade e Segurança* → *Abrir Mesmo Assim*.

O Linux precisa ser uma distribuição de 2022 para cá (glibc 2.35 ou mais nova). Em PCs, a voz precisa de um processador com AVX2.

### Compilar

Você precisa do [mise](https://mise.jdx.dev), do `gcc`, do `clang` e dos cabeçalhos do X11 e do ALSA
(no Arch: `base-devel clang libx11 alsa-lib`).

```bash
git clone https://github.com/RuvianFabrin/cerne-code-bui.git
cd cerne-code-bui
mise install
mise run dev
```

`mise run test` roda os testes, e `mise run empacotar` monta os pacotes para Linux (precisa do podman). No Windows e
no macOS, use `empacotar/windows/montar.ps1` e `empacotar/macos/montar.sh`.

### Saiba mais

- [Manual completo](docs/MANUAL.md): cada função, as configurações, o código e como publicar uma versão.
- [Plano](PLANO.md): o que já foi feito e o que falta.

### Licença

[GPL-3.0-or-later](LICENSE), exigida pelo BUI.
