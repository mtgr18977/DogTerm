# TODO do DogTerm

O que fazer a partir da 0.1.0. Atualizado em 23/12/2026.

- A ordem das seções é a ordem do trabalho. O Linux (Omarchy) vem primeiro; Windows e macOS seguem junto pelo CI.
- Cada item cita de onde veio: o [plano](docs/PLANO.md), o [contexto](docs/CONTEXTO.md) ou uma lacuna vista no código.
- Funcionalidade nova só entra na lista depois do sim do Paulo. Até lá, fica em [Ideias à espera de resposta](#ideias-à-espera-de-resposta).
- Ao terminar um item, marque a caixa no mesmo commit.

## Resumo

| Etapa | Foco | Situação |
| --- | --- | --- |
| Fases 0 e 1a | Janela, GPU, shell, cores, seleção, Farejadas parte A | Pronta, faltam as conferências abaixo |
| 0.1.0 | Primeira release para os três sistemas | Publicada em 23/12/2026 |
| 1. Fechar a fase 1a | Conferir o que o plano exigia | A fazer |
| 2. Fase 1b, comum aos três | Painéis, perfis, preferências | A fazer |
| 3. Fase 1b, por sistema | Mica, MSIX, winget, assinatura da Apple | A fazer |
| 4. Fase 2 | Blocos de comando e Farejadas parte B | A fazer |
| 5. Fase 3 | Extras | A definir no fim da fase 2 |

## 1. Fechar a fase 1a

Critérios do plano que ainda não têm um resultado registrado.

- [ ] Usar a 0.1.0 no Omarchy e anotar o que incomodar (Paulo). Os testes de Linux foram feitos no Sway, sem placa de vídeo real.
- [ ] Testar no Linux vim, htop, tmux, ssh e git
- [ ] Rodar o vttest básico e registrar o que falha
- [ ] Medir no Linux e comparar com as metas do plano:

| Medida | Meta |
| --- | --- |
| Abertura a frio | < 300 ms |
| Latência da tecla ao pixel | < 10 ms a 60 Hz |
| Memória com uma sessão | < 80 MB |

- [ ] Conferir teclado e acentos no macOS (o CI só abre o app e captura a tela)

## 2. Fase 1b, comum aos três sistemas

- [ ] Painéis divididos: dividir na horizontal e na vertical, mudar o foco e o tamanho pelo teclado e pelo mouse
- [ ] Definir como os painéis aparecem na árvore de Farejadas e como são salvos e reabertos
- [ ] Perfis: programa, argumentos, pasta e tema, com escolha ao abrir uma farejada
  - [ ] Linux e macOS: bash, zsh, fish e SSH
  - [ ] Windows: PowerShell, CMD, WSL, Git Bash e SSH
- [ ] Recarregar o `config.toml` ao vivo (hoje só o tema do Omarchy muda sem reiniciar)
- [ ] Tela de preferências
- [ ] Conferir as ligaduras com uma fonte que as tenha, como JetBrains Mono
- [ ] Uso diário por uma semana sem voltar para outro terminal (critério de saída do MVP)

## 3. Fase 1b, por sistema

- [ ] Windows: efeito Mica na janela
- [ ] Windows: instalador MSIX
- [ ] Windows: publicar no winget
- [ ] macOS: assinar e notarizar o `.dmg` (depende da decisão 2)

## 4. Fase 2: blocos e Farejadas parte B

- [ ] Ler as marcas OSC 133 (início do prompt, do comando e da saída, e código de saída)
- [ ] Ensinar bash, zsh e PowerShell a emitir as marcas
- [ ] Mostrar cada comando como bloco, com status e tempo de execução
- [ ] Recolher e abrir a saída de um bloco
- [ ] Autocompletar comandos
- [ ] Farejadas parte B: cada comando vira uma folha dentro da sua sessão

## 5. Fase 3

O plano cita estas opções e deixa a escolha para o fim da fase 2:

- [ ] Modo de leitura
- [ ] Paleta de comandos
- [ ] Sincronização pelo Google Drive
- [ ] IA opcional

## Manutenção

- [ ] Atualizar o `docs/PLANO.md`: ele ainda trata Linux e macOS como fora do MVP
- [ ] Rever o estado do `docs/CONTEXTO.md`, que é anterior à 0.1.0
- [ ] Apagar os branches já juntados: `claude/releases-ci` e `corrige-letras-que-somem` (Paulo)

## Decisões em aberto

| Nº | Decisão | Por que importa | Sugestão |
| --- | --- | --- | --- |
| 1 | Licença | O repositório é público e não tem licença, então ninguém pode reutilizar o código | Resolver antes da 0.2.0 |
| 2 | Conta de desenvolvedor da Apple (paga, anual) | Sem ela, o macOS bloqueia a primeira abertura | Esperar até haver usuários no macOS |
| 3 | Criar o branch `main` | O principal ainda se chama `claude/project-thread-lo7rh3` | Criar antes da 0.2.0 |

## Ideias à espera de resposta

Comuns em outros terminais, ausentes do DogTerm e fora do plano. Nenhuma está aprovada.

| Nº | Ideia | O que muda no uso | Sugestão |
| --- | --- | --- | --- |
| 1 | Busca no histórico | Achar um texto na saída que já rolou | 0.2.0 |
| 2 | Links clicáveis | Abrir um endereço com Ctrl+clique | 0.2.0 |
| 3 | Confirmação ao fechar | Avisar se ainda há um programa rodando | 0.2.0 |
| 4 | Renomear farejadas | Dar um nome fixo a uma sessão na árvore | 0.2.0 |
| 5 | Atalhos configuráveis | Trocar as teclas no `config.toml` | 0.2.0 |
| 6 | Transparência da janela | Ver o fundo do Hyprland; seria o par do Mica no Linux | Depois |
| 7 | Barra de rolagem | Ver a posição no histórico e arrastar | Depois |
| 8 | Notificação de comando longo | Avisar quando um comando terminar com a janela em segundo plano | Junto com os blocos |
| 9 | Protocolo de teclado do Kitty | Programas como o Neovim distinguem mais combinações de teclas | Depois |
| 10 | Imagens no terminal | Ver imagens em programas como o yazi | Depois |
| 11 | Pacote no AUR | Instalar e atualizar com `yay` no Omarchy | Depois |
