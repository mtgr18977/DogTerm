# Plano: terminal moderno para Windows (DogTerm)

Versão viva e comentável: https://claude.ai/artifact/K2oVGJ5CGuuGJXM8CuGFoZ (17/12/2026)

## Visão e objetivos

| Objetivo | Como medir | Meta do MVP |
| --- | --- | --- |
| Rápido | Tempo de abertura a frio | < 300 ms |
| Rápido | Latência tecla → pixel | < 10 ms a 60 Hz |
| Leve | Memória com 1 aba aberta | < 80 MB |
| Correto | vim, htop (WSL), PSReadLine, git, ssh, tmux | 100% da lista de teste |
| Bonito | Temas Caramelo, Floresta, Oceano (claro e escuro) + Mica | 6 combinações |
| Prático | Abas, painéis, perfis (PowerShell, CMD, WSL, Git Bash, SSH) | Todos no MVP |

Fora do MVP: IA, sincronização, plugins, macOS/Linux.

## Stack proposta

| Camada | Escolha | Alternativa |
| --- | --- | --- |
| Linguagem | Rust | Zig, C# |
| Pseudoterminal | ConPTY via `portable-pty` | winpty |
| Emulação VT | `alacritty_terminal` (parser `vte`) | Parser próprio |
| Janela | `winit` + `windows-rs` (Mica, DWM) | Tao |
| Renderização | `wgpu` (D3D12) + atlas de glifos | Direct2D/DirectWrite |
| Fontes | `cosmic-text` / `swash` + fallback DirectWrite | DirectWrite |
| Configuração | TOML com recarga ao vivo | JSON |
| Instalador | MSIX + winget | Inno Setup |

Fluxo: tecla → winit → codificação VT → ConPTY → shell → ConPTY → vte → grade → wgpu → tela.

## Fases

| Fase | Semanas | Entregas | Critério de saída |
| --- | --- | --- | --- |
| 0. Fundação | 1–2 | Repo, CI Windows, janela winit + wgpu com grade de texto | Abre em < 300 ms, 10 mil glifos a 60 fps |
| 1a. Funciona | 3–6 | ConPTY + alacritty_terminal, cores 24 bits, Unicode, rolagem, seleção | vim, htop, PSReadLine OK; vttest básico |
| 1b. Dá gosto | 7–10 | Abas, painéis, perfis, temas, Mica, ligaduras, preferências, MSIX | Uso diário por 1 semana (MVP) |
| 2. Blocos | 11–16 | OSC 133, blocos recolhíveis, status, tempo, autocomplete | Funciona em PowerShell, bash, zsh |
| 3. Extras | 17+ | Modo de leitura, paleta de comandos, sync via Google Drive, IA opcional | Definido ao fim da fase 2 |

## Riscos

| Risco | Impacto | Mitigação |
| --- | --- | --- |
| Emulação VT com defeitos | Alto | alacritty_terminal + vttest no CI |
| Peculiaridades do ConPTY | Médio | Só Windows 10 22H2+ e 11 |
| Renderização de fontes | Médio | cosmic-text + fallback DirectWrite |
| Escopo inchado | Alto | Fases com critério de saída |
| Sem Windows no ambiente do Claude | Médio | CI Windows com capturas automáticas |

## Decisões em aberto

- [x] Nome: DogTerm
- [ ] Stack: confirmar Rust + wgpu
- [ ] Licença: aberta ou privada
- [ ] Shell padrão: PowerShell 7, CMD ou WSL
