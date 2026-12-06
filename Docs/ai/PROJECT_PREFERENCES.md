# Preferências e encaminhamentos do projeto

Arquivo persistente de decisões expressas pelo usuário sobre direção, escopo,
preferências de trabalho e comportamento esperado dos agentes.

Leia este arquivo no início de cada sessão, junto com `START_HERE.md` e
`CURRENT_STATUS.md`.

## Regras de manutenção

- Adicione uma entrada assim que o usuário expressar uma preferência,
  direção ou encaminhamento novo para o projeto.
- Preserve o sentido da instrução; não o reescreva como uma suposição.
- Atualize uma entrada existente quando ela mudar.
- Não registre estado temporário, progresso ou validações neste arquivo.
- Mantenha os itens em uma lista curta e organizada.

## Entradas

- Ler obrigatoriamente `PROJECT_PREFERENCES.md` e `CURRENT_STATUS.md` no início de
  cada sessão.
- Registrar neste arquivo, assim que forem expressos pelo usuário, preferências,
  decisões, direções ou encaminhamentos para o projeto.
- Manter a organização de empacotamento pronta para o AUR em `packaging/`, com
  `PKGBUILD` e `.SRCINFO` como arquivos canônicos e sem artefatos de build no
  repositório.
- O reparo iniciado com `r` no diagnóstico deve funcionar sem exigir uso manual
  do chroot. A confirmação da raiz, ESP, ponto de montagem da ESP e bootloader
  autoriza a execução automática, limitada àquele alvo e àquela operação, sem
  uma confirmação genérica posterior.
- Ao finalizar qualquer correção ou implementação, sempre atualize o relatório de estado do projeto em `Docs/reports/estado_projeto.html`.
- Nenhuma skill, pasta de fornecedores de IA (ex.: `.opencode/`), `.agents/skills`, `skills-lock.json`, `.mcp/`, `.cursor/`, `.windsurf/` ou outra coisa que afete agentes de IA deve ser commitada nem deixada de fora do `.gitignore` de forma a afetar outros clones; habilidades/plugins/MCPs locais instaladas neste clone devem ser adicionadas ao `.gitignore`.
