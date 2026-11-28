# CachyOS Boot Rescue

Aplicação Rust para diagnosticar e recuperar problemas de inicialização Linux. O padrão é identificar o sistema e apresentar evidências antes de qualquer operação que possa modificá-lo.

## Para começar

Agentes: leia [`../AGENTS.md`](../AGENTS.md), [`ai/START_HERE.md`](ai/START_HERE.md) e o [status atual](ai/CURRENT_STATUS.md). Consulte o [mapa de documentação](ai/DOCUMENTATION_MAP.md) para localizar apenas os contratos relevantes à tarefa.

O status canônico registra as Fases 1–7 concluídas e a Fase 8 concluída com ressalvas explícitas. Não confunda implementação, testes automatizados e compatibilidade em hardware real.

## Documentação

| Assunto | Documento |
|---|---|
| Início e seleção de contexto | [`ai/START_HERE.md`](ai/START_HERE.md) |
| Status verificado | [`ai/CURRENT_STATUS.md`](ai/CURRENT_STATUS.md) |
| Decisões e limites | [`ai/PROJECT_CONTEXT.md`](ai/PROJECT_CONTEXT.md) |
| Documentos por tarefa | [`ai/DOCUMENTATION_MAP.md`](ai/DOCUMENTATION_MAP.md) |
| Regras Rust | [`ai/DEVELOPMENT_RULES.md`](ai/DEVELOPMENT_RULES.md) |
| Fluxo de trabalho | [`ai/TASK_WORKFLOW.md`](ai/TASK_WORKFLOW.md) |
| Roadmap e critérios de fase | [`planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md`](planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md) |
| Interfaces e comportamento dos módulos | [`modules/`](modules/) |
| Backup, transações e rollback | [`modules/backup.md`](modules/backup.md), [`safety/BACKUP_POLICY.md`](safety/BACKUP_POLICY.md), [`safety/ROLLBACK.md`](safety/ROLLBACK.md) |
| Operações destrutivas | [`safety/DESTRUCTIVE_OPERATIONS.md`](safety/DESTRUCTIVE_OPERATIONS.md), [`architecture/PRIVILEGE_MODEL.md`](architecture/PRIVILEGE_MODEL.md) |
| Tratamento de erros | [`architecture/ERROR_HANDLING.md`](architecture/ERROR_HANDLING.md) |
| Schemas de backup | [`schemas/backup/`](schemas/backup/) |
| Domínio Linux | [`domain/`](domain/) |
| Testes e cobertura conhecida | [`testing/HARDWARE_MATRIX.md`](testing/HARDWARE_MATRIX.md) |
| Referências upstream | [`../Sources/references/README.md`](../Sources/references/README.md) |

`Sources/` contém projetos e referências independentes; não copie seu código para este crate sem justificativa.

## Build e testes

Execute na raiz do repositório:

```bash
cd cachyos-boot-rescue
cargo build --locked
cargo test --all-targets
```

As verificações adicionais (`cargo fmt` e `cargo clippy`) e regras de segurança estão em [`ai/DEVELOPMENT_RULES.md`](ai/DEVELOPMENT_RULES.md) e [`../AGENTS.md`](../AGENTS.md).
