# Documentação

Leia o [status atual](ai/CURRENT_STATUS.md) e consulte apenas os contratos
necessários à tarefa no [mapa de documentação](ai/DOCUMENTATION_MAP.md).

| Necessidade | Referência |
|---|---|
| Contexto e decisões do projeto | [`ai/PROJECT_CONTEXT.md`](ai/PROJECT_CONTEXT.md) |
| Regras para agentes e desenvolvimento | [`../AGENTS.md`](../AGENTS.md), [`ai/TASK_WORKFLOW.md`](ai/TASK_WORKFLOW.md) |
| Plano ativo de refinamento da TUI | [`planning/TUI_REFINEMENT_4_PHASES.md`](planning/TUI_REFINEMENT_4_PHASES.md) |
| Arquitetura e comportamento dos módulos | [`architecture/`](architecture/), [`modules/`](modules/) |
| Segurança de operações e rollback | [`safety/`](safety/), [`schemas/backup/`](schemas/backup/) |
| Domínios Linux (UEFI, filesystems, Chroot) | [`domain/`](domain/) |
| Debug, fixtures e cenários não testados | [`testing/`](testing/), [`spikes/`](spikes/) |
| Build e distribuição Arch | [`development/PACKAGING.md`](development/PACKAGING.md), [`development/RELEASES.md`](development/RELEASES.md) |

O diretório mantém referências operacionais e técnicas para debug/refinamento.
Planos e especificações das fases iniciais concluídas foram removidos; o código,
os testes atuais e os contratos de segurança são a fonte para o comportamento
vigente.
