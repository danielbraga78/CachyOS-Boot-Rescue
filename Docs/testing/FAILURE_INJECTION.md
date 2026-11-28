# Guia de Injeção de Falhas

## Visão Geral

A injeção de falhas valida que o sistema falha de forma segura: detecta o erro, preserva o estado original, reporta claramente o que aconteceu e não deixa recursos órfãos (mounts, processos, locks, arquivos temporários).

## Padrões de Injeção

### 1. Falhas de Preflight (Antes do Backup)

Injetadas via fixtures de descoberta/reparo com dados inválidos.

```rust
// Exemplo: ESP sem espaço
let env = BootEnvironment {
    primary_esp: Some(EspInfo { free_space: Some(0), .. }),
    ..
};
let result = GrubRepair.build_repair_plan(&env, &candidate, &[], &chroot);
// Espera: Err(Error::validation("Espaço livre insuficiente na ESP"))
```

**Cenários cobertos**:
- `FreeSpace` insuficiente na ESP ou partição de boot
- `MountPoint` não montado (ESP, root, boot)
- `PathExists` falha (ferramenta, config, kernel, módulos)
- `CommandExists` falha (`grub-install`, `mkinitcpio`, `chroot`, `install`)
- `WritablePath` falha (diretório só leitura, permissão negada)
- UUID/PARTUUID ausente ou não resolvível
- Layout desconhecido (`BootLayout::Unknown`)
- Múltiplos kernels em diretórios de boot diferentes (ambíguo)
- Múltiplos `limine.conf` válidos (ambíguo)
- Entrada EFI apontando para `EFI/Microsoft` ou `EFI/BOOT/BOOTX64.EFI`

### 2. Falhas de Backup (Durante Criação)

Injetadas via hooks de teste em `src/operations/backup.rs`.

```rust
// Hook interno para testes
#[cfg(test)]
pub fn test_hook_inject_backup_failure(backup_root: &Path, target: &Path) {
    // Substituir target por symlink para fora da raiz autorizada
    // ou remover permissão de escrita
}
```

**Cenários cobertos**:
- Target substituído por symlink após captura de metadados (TOCTOU)
- Diretório de backup substituído por symlink (proteção contra path traversal)
- Falha de I/O durante cópia (disco cheio, permissão)
- Hash divergente após cópia (corrupção)
- Arquivo modificado externamente durante backup

### 3. Falhas de Comando (Durante Apply)

Injetadas via comando controlado que falha determinísticamente.

```rust
// No RepairStep, usar comando que falha:
commands: vec![vec!["/bin/false"]]  // exit code 1
commands: vec![vec!["sleep", "10"]] // timeout (configurado em Transaction)
commands: vec![vec!["/nonexistent/command"]] // não encontrado
```

**Cenários cobertos**:
- Exit code não-zero (`grub-install` falha, `mkinitcpio` falha)
- Timeout (comando excede `command_timeout` da transação)
- Comando não encontrado (ferramenta ausente no chroot)
- Sinal fatal (SIGKILL, SIGSEGV)
- Output excede limite (`stdout_limit`, `stderr_limit`)

### 4. Falhas de Validação Pós-Reparo

Injetadas via fixture com estado final inválido.

```rust
// Validação verifica:
StepValidation {
    requirements: vec![
        PreflightRequirement::PathExists { path: grub_cfg }, // não criado
        PreflightRequirement::PathExists { path: kernel },   // não referenciado
    ]
}
```

**Cenários cobertos**:
- Arquivo esperado não criado (`grub.cfg`, `limine.efi`, initramfs)
- `grub.cfg` não referencia kernels detectados
- `limine.conf` sintaxe inválida após reparo
- Initramfs não gerado para kernel declarado
- Permissões/ownership incorretos no arquivo restaurado

### 5. Falhas de Rollback

Injetadas via hook `test_hook_inject_concurrent_modification_in_window`.

```rust
// Em restore_one(), entre re-validação e rename:
#[cfg(test)]
pub fn test_hook_inject_concurrent_modification(backup_root: &Path, target: &Path) {
    // Thread externa modifica target exatamente na janela
}
```

**Cenários cobertos**:
- Arquivo modificado externamente entre re-validação e `rename` (TOCTOU residual)
- Backup corrompido (hash não confere)
- Permissão negada ao restaurar (arquivo imutável, só leitura)
- Target removido externamente antes do restore
- Falha de I/O durante `rename` atômico

### 6. Falhas de Recuperação/Retomada

Injetadas corrompendo `recovery-state.json` ou `journal.jsonl`.

```rust
// Marker com versão errada, session_id errado, estado inconsistente
// Journal truncado no último record
```

**Cenários cobertos**:
- `recovery-state.json` versão incompatível
- `session_id` não confere com journal
- Journal truncado (última linha incompleta)
- Marker diz `Applying` mas journal diz `BackedUp`
- Resume sem confirmação nova (deve exigir re-confirmação)

---

## Hooks de Teste Disponíveis

Em `src/operations/backup.rs` (apenas `#[cfg(test)]`):

| Hook | Descrição |
|------|-----------|
| `test_hook_inject_backup_failure` | Falha na criação do backup |
| `test_hook_inject_concurrent_modification_in_window` | Modificação concorrente na janela TOCTOU do rollback |
| `test_hook_inject_command_failure` | Falha simulada no comando (exit code, timeout) |
| `test_hook_inject_journal_append_failure` | Falha ao gravar journal (disco cheio) |

---

## Escrevendo Novos Testes de Injeção

### Template

```rust
#[test]
fn test_failure_injection_<cenario>() {
    // 1. Setup: tempdir, fixtures, estado inicial
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    // ... criar arquivos, estrutura ...

    // 2. Injetar falha: modificar fixture, usar hook, ou comando que falha
    // ...

    // 3. Executar fluxo até ponto de falha
    let mut transaction = authorized_transaction(&root, &backup_root, steps);
    transaction.run_preflight().unwrap();
    transaction.create_backup().unwrap();
    confirm_existing(&mut transaction);

    // 4. Verificar comportamento seguro
    let result = transaction.apply_step(&step_id);
    assert!(result.is_err()); // ou assert!(result.unwrap().failed)

    // 5. Verificar limpeza: sem mounts órfãos, processos, locks, temp files
    // ...

    // 6. Verificar relatório: erro primário preservado, failed_paths, mensagens claras
    // ...
}
```

### Checklist de Verificação

- [ ] **Erro primário preservado**: Não mascarado por erro de limpeza
- [ ] **Failed paths reportados**: `RollbackResult.failed_paths` ou `RepairResult.failed_paths` preenchido
- [ ] **Limpeza de mounts**: `mount | grep <tempdir>` vazio após teste
- [ ] **Limpeza de processos**: Nenhum child process órfão (verificar `ps aux`)
- [ ] **Lock liberado**: `.lock` file removido ou stale detection funciona
- [ ] **Terminal restaurado**: Se TUI envolvida, raw mode desabilitado
- [ ] **Logs sanitizados**: Segredos não vazam em journal/error messages
- [ ] **Determinístico**: Testa passa 100% das vezes (sem race conditions)

---

## Cenários Prioritários para Fase 9

| ID | Cenário | Camada | Status |
|----|---------|--------|--------|
| FI-01 | ESP sem espaço livre | Preflight | 🔄 Planejado |
| FI-02 | UUID ausente no fstab | Preflight | 🔄 Planejado |
| FI-03 | Mountpoint ocupado | Preflight | 🔄 Planejado |
| FI-04 | ESP não montada | Preflight | 🔄 Planejado |
| FI-05 | grub.cfg inválido | Validação | 🔄 Planejado |
| FI-06 | limine.conf inválido | Validação | 🔄 Planejado |
| FI-07 | grub-install ausente | Comando | 🔄 Planejado |
| FI-08 | mkinitcpio ausente | Comando | 🔄 Planejado |
| FI-09 | Timeout de comando | Comando | 🔄 Planejado |
| FI-10 | Interrupção SIGTERM durante apply | Transação | 🔄 Planejado |
| FI-11 | Modificação concorrente no rollback | Rollback | ✅ Existe (hook) |
| FI-12 | Recovery state corrompido | Recuperação | 🔄 Planejado |

---

## Execução

```bash
# Todos os testes de failure injection
cargo test failure_injection

# Específico
cargo test test_failure_injection_esp_no_space
cargo test test_restore_one_detects_concurrent_modification_in_window
```