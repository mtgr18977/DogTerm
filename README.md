# DogTerm

Terminal moderno, rápido e bonito para Windows, irmão do [Dog Browser](https://github.com/mtgr18977/DogBrowser).

> Status: fase 0 (protótipo). Já abre o PowerShell com renderização na GPU, cores, temas e seleção.

## O que vai ser

- Renderização na GPU (`wgpu` sobre Direct3D 12), abertura em menos de 300 ms
- ConPTY nativo: PowerShell, CMD, WSL, Git Bash e SSH
- Abas, painéis divididos e perfis
- Temas do Dog Browser (Caramelo, Floresta, Oceano e outros), claro e escuro, com Mica
- Fase 2: blocos de comando no estilo Warp (saída recolhível, status, tempo de execução)

## Plano

O plano completo está em [docs/PLANO.md](docs/PLANO.md).

## Farejadas

No lugar das abas, o DogTerm tem a mesma árvore do Dog Browser. Cada shell aberto a partir de outro vira filho dele e herda a pasta atual. Os nomes saem sozinhos do título do programa ou da pasta (o DogTerm ensina o PowerShell, o cmd e o bash a anunciar a pasta). A árvore é salva ao fechar e reaberta na próxima vez (`restaurar = false` desliga). Na fase 2, cada comando vai aparecer como folha dentro da sua sessão.

## Rodando

Precisa do [Rust](https://rustup.rs) (stable).

```powershell
cargo run --release
```

O executável fica em `target/release/dogterm.exe`. O CI também publica o `.exe` pronto como artefato (`DogTerm-windows-x64`).

### Atalhos

| Atalho | Ação |
| --- | --- |
| Ctrl+Shift+C / Ctrl+Shift+V | Copiar / colar |
| Clique direito | Copia a seleção ou, sem seleção, cola |
| Ctrl+= / Ctrl+- | Aumentar / diminuir a fonte |
| Shift+PageUp / Shift+PageDown | Rolar o histórico |
| Roda do mouse | Rolar o histórico |
| Ctrl+Shift+T | Nova farejada, filha da atual e na mesma pasta |
| Ctrl+Shift+N | Nova farejada raiz |
| Ctrl+Shift+W ou clique do meio | Fechar a farejada |
| Ctrl+Tab / Ctrl+Shift+Tab | Próxima / anterior na árvore |
| Ctrl+Shift+B | Mostrar ou esconder a barra de Farejadas |

### Configuração

Arquivo opcional em `%APPDATA%\DogTerm\config.toml`:

```toml
modo = "sistema"        # sistema, claro ou escuro
acento = "caramelo"     # caramelo, oceano, floresta, lavanda, cereja, grafite
fonte = "Cascadia Mono" # padrão: Cascadia Mono, depois Consolas
tamanho_fonte = 15
shell = "pwsh.exe"      # padrão: PowerShell 7 se existir, senão Windows PowerShell
shell_args = ["-NoLogo"]
historico = 10000
restaurar = true        # reabrir as farejadas da última vez
```

Também dá para testar pela linha de comando: `dogterm --modo claro --acento oceano`.

## Arquitetura

| Arquivo | Papel |
| --- | --- |
| `src/main.rs` | Janela (winit), eventos de teclado e mouse |
| `src/farejadas.rs` | Árvore de sessões, nomes, salvar e reabrir |
| `src/osc.rs` | Lê a pasta atual que o shell anuncia (OSC 7 e OSC 9;9) |
| `src/terminal.rs` | ConPTY + emulador VT (`alacritty_terminal`) |
| `src/renderer.rs` | Desenho na GPU (`wgpu` + `glyphon`) e capturas de tela |
| `src/input.rs` | Teclas → sequências VT |
| `src/theme.rs` | Temas e paleta de 256 cores |
| `src/config.rs` | Configuração TOML |
