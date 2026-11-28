# Estratégia de Testes — CachyOS Boot Rescue

## Visão Geral

Esta documento define a estratégia de testes em camadas para validar o CachyOS Boot Rescue. O princípio fundamental: **testes automatizados nunca usam discos reais do host**; usam fixtures sintéticos, mocks, diretórios temporários e, quando disponível, VMs descartáveis.

## Camadas de Teste

### Camada 1 — Unitário (Já implementada)
- **Escopo**: Funções puras, parsing, validação, serialização
- **Ferramentas**: `cargo test`, fixtures JSON em `tests/fixtures/`
- **Cobertura**: `lsblk`/`blkid` parsing, descoberta ESP, detecção Linux, validação fstab, kernels/initramfs, diagnóstico GRUB/Limine, sanitização
- **Execução**: `cargo test --lib` (252 testes unitários)

### Camada 2 — Integração com Mocks (Parcial → Expandir)
- **Escopo**: Fluxos completos discovery → mount → chroot → diagnóstico → plano de reparo
- **Ferramentas**: `tempfile::tempdir()`, injeção de dependências para comandos externos
- **Cenários**:
  - Descoberta completa com múltiplas ESPs, LUKS, Btrfs
  - Planejamento de montagem com fstab complexo
  - Chroot preparado, comandos capturados
  - Diagnóstico só leitura (GRUB, Limine, kernels, initramfs, EFI)
  - Construção de `RepairPlan` para GRUB, Limine, initramfs
  - Transação: preflight → backup → confirmação → apply → validação → commit/rollback
- **Execução**: `cargo test --test integration_repair_tests` (21 testes de integração de reparo)

### Camada 3 — Imagem de Filesystem (Não implementada)

- **Escopo**: Testes com loop devices e imagens de disco reais (ext4, btrfs, vfat, LUKS)
- **Ferramentas**: `losetup`, `mkfs.*`, `mount` (requer root/CI com capacidades)
- **Cenários**:
  - Montagem real de partição root + ESP + boot
  - Backup/restauração de arquivos reais com permissões, ownership, timestamps
  - Verificação de symlinks, hardlinks, atributos estendidos
  - Rollback atômico com `rename`
- **Execução**: Não implementada neste ambiente — requer privilégios de root e harness seguro.
- **Limitação**: Não executada por padrão; cenários reportados como `untested`.

### Camada 4 — VM UEFI (Não disponível — marcar como `untested`)
- **Escopo**: Boot real, instalação GRUB/Limine, dual boot Windows
- **Ferramentas**: QEMU/KVM + OVMF, snapshots, cloud-init
- **Cenários**: Ver matriz em `HARDWARE_MATRIX.md`
- **Status**: **Não executado** — ambiente não disponível
- **Critério**: Se não houver VM, cenários ficam `untested`, nunca `tested`

## Princípios de Design

1. **Fixtures sintéticos**: Todos os dados de hardware vêm de JSONs baseados em saídas reais de `lsblk --json` e `blkid -o json`
2. **Isolamento**: Cada teste cria seu próprio `tempdir`; nenhum estado compartilhado
3. **Determinismo**: Timeouts, limites de saída, seeds fixas para UUIDs
4. **Sem side effects**: Testes não modificam `/boot`, `/etc`, ESP, NVRAM, discos do host
5. **Rastreabilidade**: Cada teste mapeia para critério de aceitação da fase correspondente

## Como Executar

```bash
# Todas as camadas 1-2 (padrão, sem root)
cargo test --all-targets

# Apenas unitários (Camada 1)
cargo test --lib

# Apenas integração com mocks (Camada 2)
cargo test --test integration_repair_tests

# Apenas verificações de segurança (Camada 2)
cargo test --test safety_verification_tests

# Apenas injeção de falhas (Camada 2)
cargo test --test failure_injection_tests

# Camada 3 (imagem de filesystem) — não implementada, requer root
# Não executada neste ambiente.

# Camada 4 (VM UEFI) — não automatizada
# Nenhuma VM/QEMU/OVMF foi criada ou testada. Cenários de VM são `untested`.
```

## Cobertura por Fase

| Fase | Camada 1 | Camada 2 | Camada 3 | Camada 4 |
|------|----------|----------|----------|----------|
| 1 Fundação | ✅ | ✅ | N/A | N/A |
| 2 Logging | ✅ | ✅ | N/A | N/A |
| 3 Descoberta | ✅ | ✅ | N/A | N/A |
| 4 Storage/Chroot | ✅ | ✅ | Parcial | N/A |
| 5 TUI | ✅ | ✅ | N/A | N/A |
| 6 Diagnóstico | ✅ | ✅ | N/A | N/A |
| 7 Backup/Transação | ✅ | ✅ | Parcial | N/A |
| 8 Reparadores | ✅ | ✅ | Parcial | **untested** |
| 9 Integração | ✅ | ✅ | Planejado | **untested** |

## Adicionando Novos Testes

1. **Unitário**: Adicionar `#[cfg(test)] mod tests` no módulo ou arquivo em `tests/`
2. **Integração**: Criar arquivo em `tests/` com `#[tokio::test]`, usar fixtures de `tests/fixtures/`
3. **Fixture novo**: Adicionar JSON em `tests/fixtures/lsblk/` (fixtures de `repair/` estão planejadas, ainda não criadas).
4. **Failure injection**: Usar hooks em `src/operations/backup.rs` (ex: `test_hook_inject_failure`)

## Métricas de Qualidade

- `cargo test --all-targets`: 0 falhas
- `cargo clippy --all-targets --all-features -- -D warnings`: 0 warnings
- `cargo fmt --check`: passa
- Cobertura de código: `cargo tarpaulin` (opcional)
- Auditoria: `cargo audit` e `cargo deny check` estão instalados e foram executados; veja o resultado registrado em `Docs/ai/CURRENT_STATUS.md` e `Docs/testing/HARDWARE_MATRIX.md`.