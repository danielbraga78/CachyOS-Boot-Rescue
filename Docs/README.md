# CachyOS Boot Rescue

Aplicação Rust para diagnosticar e recuperar problemas de inicialização Linux. O padrão é identificar o sistema e apresentar evidências antes de qualquer operação que possa modificá-lo.

## Para começar

Agentes: leia [`../AGENTS.md`](../AGENTS.md), [`ai/START_HERE.md`](ai/START_HERE.md) e o [status atual](ai/CURRENT_STATUS.md). Consulte o [mapa de documentação](ai/DOCUMENTATION_MAP.md) para localizar apenas os contratos relevantes à tarefa.

O status canônico registra as Fases 1–9 concluídas e a Fase 10 (empacotamento e releases) em andamento. O pacote atual é um candidato de teste; não confunda implementação, testes automatizados e compatibilidade em hardware real.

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
| Empacotamento e releases | [`development/PACKAGING.md`](development/PACKAGING.md), [`development/RELEASES.md`](development/RELEASES.md) |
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

## Instalação via pacote Arch

O candidato de teste do CachyOS Boot Rescue é distribuído como pacote Arch
Linux (`.pkg.tar.zst`), instalável com `pacman -U`. Não é uma release estável.
Instalar ou remover o pacote não modifica discos, EFI, NVRAM nem executa
reparos.

Baixe o pacote principal (sem sufixo `-debug`) e confira os checksums na
[pré-release `v0.1.0-test.2` do GitHub](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.2).

```bash
# Instalar
sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst

# Atualizar
sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst

# Remover
sudo pacman -R cachyos-boot-rescue

# Verificar que o binário funciona
cachyos-boot-rescue --version
```

Dependências:

- Obrigatória: `gcc-libs` (parte do sistema base Arch/CachyOS).
- Opcionais (detectadas em tempo de execução): `grub`, `limine`,
  `mkinitcpio`, `efibootmgr`.

Caminhos instalados:

| Destino | Conteúdo |
|---------|----------|
| `/usr/bin/cachyos-boot-rescue` | Binário |
| `/usr/share/licenses/cachyos-boot-rescue/` | Licenças MIT e Apache-2.0 |
| `/usr/share/doc/cachyos-boot-rescue/` | Documentação |
| `/var/lib/cachyos-boot-rescue/` | Diretório de dados (vazio) |
| `/var/log/cachyos-boot-rescue/` | Diretório de logs (vazio) |

Mais detalhes: [`development/PACKAGING.md`](development/PACKAGING.md),
[`development/RELEASES.md`](development/RELEASES.md).

**Aviso:** este software interage com armazenamento e configuração de boot.
Descoberta e diagnóstico são somente leitura; reparos e operações de
montagem/chroot podem alterar o sistema-alvo. Nunca use como único recurso de
recuperação de sistemas importantes sem backups independentes.
