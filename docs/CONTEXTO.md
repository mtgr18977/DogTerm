# DogTerm: contexto para o projeto novo

## O que é

O DogTerm é um terminal moderno para Windows, Linux e macOS (como Warp e Ghostty), irmão do Dog Browser e com os mesmos temas. Repositório: https://github.com/mtgr18977/DogTerm. Plano completo (documento): https://claude.ai/artifact/K2oVGJ5CGuuGJXM8CuGFoZ. Uma cópia do plano está em `docs/PLANO.md` no repositório.

Eu (Paulo) escrevo em português, então responda em português.

## Estado atual (23/12/2026)

- Branch em uso: `claude/project-thread-lo7rh3`. É o branch padrão do repo e ainda não existe `main`. Todo o trabalho foi enviado direto nele. O último commit é `b09f34c`, com o CI verde.
- A fase 0 está pronta e o começo da 1a também: janela, renderização na GPU, ConPTY, cores 24 bits e 256, negrito, itálico, sublinhado, seleção com o mouse, copiar e colar, rolagem e temas.
- As Farejadas (parte A) estão prontas: uma árvore de sessões na barra lateral, no lugar das abas.

## Linux e macOS (branch `claude/linux-macos`)

Eu uso Omarchy (Arch, Hyprland, Wayland), então o Linux vem primeiro.

- No Omarchy, Super+C e Super+V chegam como Ctrl+Insert e Shift+Insert, e o Super+Enter abre o terminal pelo `xdg-terminal-exec`, com `--working-directory`, `--app-id` e `-e`.
- A pasta de cada farejada vem do sistema (`/proc` ou `proc_pidinfo`), sem ensinar nada ao shell. Só o Windows depende de OSC 7 e 9;9.
- A fonte padrão é a do fontconfig. `tema = "omarchy"` lê `~/.config/omarchy/current/theme/colors.toml` e acompanha a troca.
- Só a primeira janela restaura e salva a árvore (`farejadas.lock`).
- O texto composto (teclas mortas no macOS, métodos de entrada no Linux) chega por `WindowEvent::Ime`. No Windows isso está desligado.
- A aba Actions > Release (`release.yml`) roda o CI e publica os três instaláveis no GitHub, na versão do `Cargo.toml`.
- O CI gera o pacote do Arch (`packaging/arch`) e o `.dmg` universal (`packaging/macos/empacotar.sh`).
- Para testar em Wayland sem tela: `sway` com `WLR_BACKENDS=headless`, `wtype` para digitar e `grim` para capturar. Deixe um `wtype -s 3000000` rodando, senão a janela perde o foco entre um `wtype` e outro e some com letras.

## Stack

| Camada | Escolha |
| --- | --- |
| Linguagem | Rust (edição 2024) |
| Janela | winit 0.30 |
| GPU | wgpu 30 (DX12 no Windows) |
| Texto | glyphon 0.12 / cosmic-text 0.19; fonte padrão Cascadia Mono, depois Consolas |
| Emulação VT e ConPTY | alacritty_terminal 0.26 (o módulo `tty` dele faz o ConPTY) |
| Configuração | TOML em `%APPDATA%\DogTerm\config.toml` |

## Arquivos

| Arquivo | Papel |
| --- | --- |
| `src/main.rs` | Janela, eventos, atalhos e Farejadas na interface |
| `src/terminal.rs` | Sessão (ConPTY + alacritty_terminal) e integração com o shell |
| `src/renderer.rs` | Desenho (retângulos + texto), barra lateral e capturas de tela |
| `src/farejadas.rs` | Árvore de sessões, nomes, salvar e reabrir |
| `src/osc.rs` | Lê a pasta atual que o shell anuncia (OSC 7 e OSC 9;9) |
| `src/input.rs` | Teclas → sequências VT (função `translate`, testável) |
| `src/theme.rs` | Claro e escuro + 6 acentos do Dog Browser |
| `src/config.rs` | Configuração |

## Decisões já tomadas

- Stack em Rust, aceita quando eu disse "vamos implementar".
- O nome é DogTerm.
- Farejadas: escolhi a opção C. Na parte A, as sessões formam uma árvore no lugar das abas, e isso já está feito. Na parte B, cada comando vira uma folha dentro da sua sessão. A parte B depende dos blocos estilo Warp (OSC 133) da fase 2.
- Uma sessão nova filha herda a pasta da mãe. O DogTerm ensina o PowerShell (embrulha o `prompt`), o cmd (variável `PROMPT`) e o bash (`PROMPT_COMMAND`) a anunciar a pasta.
- A árvore é salva em `%APPDATA%\DogTerm\farejadas.toml` e reaberta ao iniciar (`restaurar = false` desliga).

## Atalhos

| Atalho | Ação |
| --- | --- |
| Ctrl+Shift+T | Nova farejada filha, na mesma pasta |
| Ctrl+Shift+N | Nova farejada raiz |
| Ctrl+Shift+W ou clique do meio | Fechar a farejada |
| Ctrl+Tab / Ctrl+Shift+Tab | Próxima / anterior |
| Ctrl+Shift+B | Mostrar ou esconder a barra |
| Ctrl+Shift+C / V, clique direito | Copiar / colar |
| Ctrl+= / Ctrl+- | Tamanho da fonte |
| Shift+PageUp/PageDown, roda do mouse | Rolar o histórico |

## Como testar

- No Windows: baixe o artefato `DogTerm-windows-x64` da última execução do CI (aba Actions do repo), ou rode `cargo run --release`.
- O CI (`.github/workflows/ci.yml`, em `windows-latest`) roda fmt, testes (18), build release, capturas e clippy, nessa ordem. As capturas vêm de `dogterm.exe --screenshot x.png [--command "..."] [--demo-farejadas] [--modo claro|escuro] [--acento ...]`, que também grava `x.txt` com o texto da tela. As PNGs saem em base64 no log do job, porque o container do Claude não consegue baixar artefatos.
- No Linux (container do Claude): instale `mesa-vulkan-drivers libvulkan1 libegl1 libxkbcommon-x11-0` e use `xvfb-run -a target/debug/dogterm --screenshot ...`. O `xdotool type` serve para simular digitação.

## Letras que sumiam ao digitar

Relatei que "o bloco de escrita come algumas letras". Causa mais provável, reproduzida no Windows do CI: no tema claro, o PSReadLine pinta números, argumentos e nomes de branco, e a letra chegava ao shell mas não aparecia no fundo branco. Agora `Rgb::legible_on` (`src/theme.rs`) garante contraste de 4,5:1 (3:1 no texto esmaecido).

- O job `digitacao` do CI (`ci/digitar.ps1`) digita com teclas de verdade em ABNT2, no PowerShell 7 e no 5.1, em 100%, 125% e 150%. Ele falha se uma letra não chegar ao shell ou não aparecer na imagem.
- Bug corrigido antes (`b09f34c`): tecla morta seguida de espaço (~ ^ ´ ` no ABNT2) perdia o acento.

## Próximos passos

1. Fase 1b: painéis divididos, perfis (PowerShell, CMD, WSL, Git Bash, SSH), Mica, tela de preferências, instalador MSIX.
2. Fase 2: blocos estilo Warp (OSC 133) e Farejadas parte B (comandos como folhas).
3. Considerar criar um branch `main` e passar a usar pull requests.
