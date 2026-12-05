# Mapa da documentação

Abra somente o material necessário à tarefa. O estado atual fica em [`CURRENT_STATUS.md`](CURRENT_STATUS.md); a fonte de segurança geral é [`../../AGENTS.md`](../../AGENTS.md).

| Tarefa | Documentos |
|---|---|
| Estado atual e foco de refinamento | [`CURRENT_STATUS.md`](CURRENT_STATUS.md) |
| Descoberta de discos, ESP e boot | [`modules/discovery.md`](../modules/discovery.md), [`domain/UEFI.md`](../domain/UEFI.md), [`domain/EFI_PARTITIONS.md`](../domain/EFI_PARTITIONS.md), [`domain/FILESYSTEMS.md`](../domain/FILESYSTEMS.md) |
| fstab, Btrfs, montagem e Chroot | [`modules/storage.md`](../modules/storage.md), [`modules/chroot.md`](../modules/chroot.md), [`domain/FSTAB_CRYPTTAB.md`](../domain/FSTAB_CRYPTTAB.md), [`domain/BTRFS.md`](../domain/BTRFS.md), [`domain/CHROOT.md`](../domain/CHROOT.md) |
| Backup e transações | [`modules/backup.md`](../modules/backup.md), [`safety/BACKUP_POLICY.md`](../safety/BACKUP_POLICY.md), [`schemas/backup/`](../schemas/backup/) |
| Rollback e recuperação | [`safety/ROLLBACK.md`](../safety/ROLLBACK.md), [`architecture/ERROR_HANDLING.md`](../architecture/ERROR_HANDLING.md) |
| Modelo de ameaça | [`safety/THREAT_MODEL.md`](../safety/THREAT_MODEL.md) |
| Operações destrutivas | [`safety/DESTRUCTIVE_OPERATIONS.md`](../safety/DESTRUCTIVE_OPERATIONS.md), [`architecture/PRIVILEGE_MODEL.md`](../architecture/PRIVILEGE_MODEL.md) |
| Cobertura e ambientes não testados | [`testing/HARDWARE_MATRIX.md`](../testing/HARDWARE_MATRIX.md) |
| Reproduzir falhas e validar mudanças | [`testing/TEST_STRATEGY.md`](../testing/TEST_STRATEGY.md), [`testing/FAILURE_INJECTION.md`](../testing/FAILURE_INJECTION.md), [`spikes/architecture-cgroup-command-containment-spike.md`](../spikes/architecture-cgroup-command-containment-spike.md) |
| Desenvolvimento e validação | [`DEVELOPMENT_RULES.md`](DEVELOPMENT_RULES.md), [`TASK_WORKFLOW.md`](TASK_WORKFLOW.md) |
| Refinamento da TUI (4 fases) | [`../planning/TUI_REFINEMENT_4_PHASES.md`](../planning/TUI_REFINEMENT_4_PHASES.md) |
| Refinamento do fluxo de chroot e recuperação | [`../planning/CHROOT_RECOVERY_FLOW_REFINEMENT.md`](../planning/CHROOT_RECOVERY_FLOW_REFINEMENT.md) |
| Instrucoes de agentes e preferências persistentes | [`../../AGENTS.md`](../../AGENTS.md), [`START_HERE.md`](START_HERE.md), [`PROJECT_PREFERENCES.md`](PROJECT_PREFERENCES.md), [`CURRENT_STATUS.md`](CURRENT_STATUS.md) |
| Fontes externas | [`../../Sources/references/README.md`](../../Sources/references/README.md) |

Não liste aqui documentos futuros: inclua um caminho somente depois que o arquivo existir.
