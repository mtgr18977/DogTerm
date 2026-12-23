# DogTerm

Terminal moderno, rápido e bonito para Windows, Linux e macOS, irmão do [Dog Browser](https://github.com/mtgr18977/DogBrowser).

> Status: em desenvolvimento. Já abre o seu shell com renderização na GPU, cores, temas, seleção e Farejadas.

## O que vai ser

- Renderização na GPU (`wgpu` sobre Direct3D 12, Vulkan ou Metal), abertura em menos de 300 ms
- No Windows, ConPTY nativo: PowerShell, CMD, WSL, Git Bash e SSH
- Abas, painéis divididos e perfis
- Temas do Dog Browser (Caramelo, Floresta, Oceano e outros), claro e escuro, com Mica
- Fase 2: blocos de comando no estilo Warp (saída recolhível, status, tempo de execução)

## Plano

O plano completo está em [docs/PLANO.md](docs/PLANO.md). O que vem agora está em [TODO.md](TODO.md).

## Farejadas

No lugar das abas, o DogTerm tem a mesma árvore do Dog Browser. Cada shell aberto a partir de outro vira filho dele e herda a pasta atual. Os nomes saem sozinhos do título do programa ou da pasta (no Linux e no macOS o sistema informa a pasta de qualquer shell; no Windows, o DogTerm ensina o PowerShell e o cmd a anunciá-la). A árvore é salva e reaberta na próxima vez (`restaurar = false` desliga). Com várias janelas, só a primeira cuida da árvore salva. Na fase 2, cada comando vai aparecer como folha dentro da sua sessão.

## Instalando

Baixe o arquivo do seu sistema na [página de releases](https://github.com/mtgr18977/DogTerm/releases).

| Sistema | Arquivo | Como instalar |
| --- | --- | --- |
| Arch, Omarchy | `dogterm-*-x86_64.pkg.tar.zst` | `sudo pacman -U dogterm-*.pkg.tar.zst` |
| macOS 11 ou mais novo | `DogTerm-*-macos-universal.dmg` | Abra o `.dmg` e arraste o DogTerm para Aplicativos |
| Windows | `DogTerm-*-windows-x64.exe` | Execute o arquivo, sem instalar |

Para testar uma versão que ainda não saiu, use os artefatos de cada execução do CI (aba Actions).

No Arch também dá para compilar o pacote: `cd packaging/arch && makepkg -si`.

O aplicativo do macOS ainda não é assinado pela Apple. Na primeira vez, o sistema bloqueia: abra Ajustes do Sistema > Privacidade e Segurança e clique em "Abrir Mesmo Assim".

### Terminal padrão no Omarchy

Para o Super+Enter abrir o DogTerm, ponha `dogterm.desktop` na primeira linha de `~/.config/xdg-terminals.list`:

```bash
sed -i '1i dogterm.desktop' ~/.config/xdg-terminals.list
```

Para usar as cores do tema atual do Omarchy, e trocar junto com ele, ponha `tema = "omarchy"` em `~/.config/dogterm/config.toml`. A fonte já é a do sistema (`omarchy font set`).

## Compilando

Precisa do [Rust](https://rustup.rs) (stable). O executável fica em `target/release`.

```
cargo run --release
```

### Publicando uma versão

1. Mude `version` no `Cargo.toml`, rode `cargo check` para atualizar o `Cargo.lock` e envie o commit.
2. Na aba Actions, abra "Release" e clique em "Run workflow". Ou envie a tag: `git tag v0.2.0 && git push origin v0.2.0`.

O workflow roda todo o CI, confere a versão e publica os arquivos dos três sistemas com o `SHA256SUMS`. Se algo falhar, nada é publicado. Versões com hífen, como `0.2.0-beta.1`, saem como pré-lançamento.

### Atalhos

No macOS, use Cmd no lugar de Ctrl+Shift e de Ctrl nos atalhos de letra e de fonte (Cmd+T, Cmd+C, Cmd+=).

| Atalho | Ação |
| --- | --- |
| Ctrl+Shift+C / Ctrl+Shift+V | Copiar / colar |
| Ctrl+Insert / Shift+Insert | Copiar / colar (Super+C / Super+V no Omarchy) |
| Clique duplo / triplo | Selecionar a palavra / a linha |
| Clique do meio no terminal | Colar a última seleção (Linux) |
| Shift + mouse | Selecionar mesmo quando o programa usa o mouse |
| Clique direito | Copia a seleção ou, sem seleção, cola |
| Ctrl+= / Ctrl+- / Ctrl+0 | Aumentar / diminuir / restaurar a fonte |
| Shift+PageUp / Shift+PageDown | Rolar o histórico |
| Roda do mouse | Rolar o histórico |
| Ctrl+Shift+T | Nova farejada, filha da atual e na mesma pasta |
| Ctrl+Shift+N | Nova farejada raiz |
| Ctrl+Shift+W ou clique do meio na barra | Fechar a farejada |
| Ctrl+Tab / Ctrl+Shift+Tab | Próxima / anterior na árvore |
| Ctrl+Shift+B | Mostrar ou esconder a barra de Farejadas |

### Configuração

Arquivo opcional em `%APPDATA%\DogTerm\config.toml` (Windows) ou `~/.config/dogterm/config.toml` (Linux e macOS):

```toml
modo = "sistema"        # sistema, claro ou escuro
acento = "caramelo"     # caramelo, oceano, floresta, lavanda, cereja, grafite
tema = "dogterm"        # dogterm, ou omarchy para seguir o tema do Omarchy
fonte = "Cascadia Mono" # padrão: a do sistema no Linux; Cascadia Mono ou Consolas no Windows
tamanho_fonte = 15
shell = "pwsh.exe"      # padrão: o seu shell; no Windows, PowerShell 7 ou Windows PowerShell
shell_args = ["-NoLogo"]
historico = 10000
restaurar = true        # reabrir as farejadas da última vez
```

Também dá para testar pela linha de comando: `dogterm --modo claro --acento oceano`. Veja as outras opções em `dogterm --help`.

## Arquitetura

| Arquivo | Papel |
| --- | --- |
| `src/main.rs` | Janela (winit), eventos de teclado e mouse |
| `src/cli.rs` | Opções da linha de comando |
| `src/farejadas.rs` | Árvore de sessões, nomes, salvar e reabrir |
| `src/osc.rs` | Lê a pasta atual que o shell anuncia (OSC 7 e OSC 9;9) |
| `src/terminal.rs` | PTY (ConPTY no Windows) + emulador VT (`alacritty_terminal`) |
| `src/renderer.rs` | Desenho na GPU (`wgpu` + `glyphon`) e capturas de tela |
| `src/input.rs` | Teclas → sequências VT |
| `src/mouse.rs` | Mouse → sequências VT |
| `src/platform.rs` | Diferenças entre sistemas e tema do Omarchy |
| `src/theme.rs` | Temas e paleta de 256 cores |
| `src/config.rs` | Configuração TOML |
| `packaging/` | Pacote do Arch e aplicativo do macOS |

## Licença

[MIT](LICENSE).
