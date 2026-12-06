# Módulo Chroot - Gerenciamento de Ambiente Chroot

## Visão Geral

O módulo `chroot` implementa a preparação e execução segura de comandos dentro de um ambiente chroot para reparação de boot. Ele gerencia:

- Montagem de pseudo-filesystems necessários (`/dev`, `/proc`, `/sys`, `/run`)
- Execução de comandos com captura de saída, timeout e sanitização
- Validação do ambiente alvo
- Limpeza transacional com rollback em falha

## Componentes Principais

### 1. ChrootManager (`chroot/mod.rs`)

Gerencia o ciclo de vida do ambiente chroot:

```rust
let mut chroot = ChrootManager::new(root_mount);
chroot.prepare()?;  // Monta pseudo-filesystems

let result = chroot.execute(&["grub-install", "/dev/sda"], None)?;

chroot.cleanup()?;  // Desmonta pseudo-filesystems
```

#### Preparação Transacional (`prepare()`)

- Verifica se `root_mount` existe e é diretório
- Monta pseudo-filesystems com `--rbind`:
  - `/dev` → `<root>/dev` (devtmpfs)
  - `/proc` → `<root>/proc` (proc)
  - `/sys` → `<root>/sys` (sysfs)
  - `/run` → `<root>/run` (tmpfs)
- **Detecta mounts pré-existentes** e não os registra como próprios
- **Rollback automático** se falhar em qualquer etapa
- **NÃO copia `/etc/resolv.conf`** do host (pode sobrescrever dados do usuário)

#### Execução Segura (`execute()`)

- **Sem shell**: Executa binário e argumentos diretamente via `chroot`
- **Timeout configurável** (padrão 60s)
- **Limites de saída independentes** para stdout/stderr (padrão 1MB cada)
- **Drenagem completa de pipes** mesmo ao truncar (evita deadlock)
- **Sanitização automática** de segredos na saída antes de logar
- **Retorna**: `exit_code`, `stdout`, `stderr`, `duration`, `timed_out`, `truncated`

#### Limpeza (`cleanup()`)

- Desmonta em ordem inversa com `umount -R`
- **Preserva mounts pré-existentes** (não desmonta)
- Retorna erro se alguma desmontagem falhar
- Permite nova tentativa

### 2. Configuração (`ChrootCommandConfig`)

```rust
pub struct ChrootCommandConfig {
    pub timeout_secs: u64,           // default: 60
    pub max_stdout_bytes: usize,     // default: 1MB
    pub max_stderr_bytes: usize,     // default: 1MB
    pub env_vars: HashMap<String, String>,
    pub working_dir: Option<PathBuf>,
}
```

### 3. Validação de Ambiente (`validate_chroot_environment`)

Verifica ferramentas essenciais **sem preparar chroot completo**:
- `bash`, `mount`, `cryptsetup`
- `grub-install`, `limine-install`
- `mkinitcpio`, `dracut`
- Retorna `ChrootValidation` com flags por ferramenta

## Ciclo de Vida no Aplicativo (TaskManager)

O `runtime::TaskManager` orquestra o ciclo de vida do chroot no app, com as
garantias abaixo, cobertas pelos testes de ciclo de vida:

- **Geração de ciclo**: cada task de chroot criada (após montagem ou por
  reentrada) recebe uma geração crescente, carimbada em `ChrootPrepared` e
  `ChrootCleanedUp`. O runtime anuncia o início com `ChrootCycleStarted`;
  o reducer adota a geração e ignora eventos de gerações antigas — a limpeza
  atrasada do ciclo encerrado nunca move a UI. Tasks avulsas (fora do
  `TaskManager`, uso em testes) carregam a geração sentinela
  `STANDALONE_CHROOT_GENERATION` (`u64::MAX`), que nunca coincide com um
  ciclo adotado pela UI.
- **Ciclo vivo vs. canal fechado**: a guarda de ciclo vivo considera o canal
  de comando vivo apenas enquanto o receiver existir. Quando a task termina
  por conta própria (por exemplo, falha de preparação), o receiver é
  descartado, o canal fica fechado e a reentrada prossegue — em vez de ser
  recusada com "Já existe um chroot ativo".
- **Troca de task** (`replace_chroot_task`): registrar uma task nova aborta e
  aguarda a anterior, garantindo a invariante de ciclo único — a limpeza de
  uma task antiga não desmonta os pseudo-fs do ciclo novo.
- **Reentrada (`ReenterChroot`)**: a tecla `c` na revisão do plano só é
  oferecida quando o plano exibido corresponde ao plano efetivamente
  montado (`SharedData::chroot_reentry_available()`); o runtime valida a
  identidade (`MountPlan::fingerprint`) e a ausência de ciclo vivo antes de
  reabrir. Recusas (sem plano, plano divergente, ciclo vivo) chegam como
  `ChrootReentryRejected` com o motivo preservado em `SharedData.last_error`
  e apresentado inline na revisão de montagem.
- **Sem transição otimista**: a UI só vai para `ChrootActive` após a
  confirmação do runtime (`ChrootCycleStarted`); falhas de limpeza do ciclo
  atual são preservadas, não descartadas.
- **Reparo**: `RunRepair` recusado (chroot não preparado, conflito, alvo
  inválido ou divergente do montado) emite `RepairBlocked` com instrução
  explícita de volta à montagem/reentrada, preservando o diagnóstico em
  curso. O reparo jamais opera sobre alvo diferente do plano montado
  (`validate_candidate_matches_executed`) e mantém backup, revisão/confirmação
  explícita, execução transacional, pós-validação e rollback.
- **Montagem real verificada** (`MountProbe`): a identidade do plano confirma
  o QUE foi montado; uma sonda (`findmnt` em produção, injetável em testes)
  confirma que a raiz AINDA ESTÁ montada antes de reabrir o chroot ou
  preparar/executar o diagnóstico de reparo — desmontagem externa recusa a
  operação com instrução de remontar.
- **Fronteira de teste**: a execução da task de chroot é injetável
  (`ChrootTaskRunner`); os testes do TaskManager usam um simulador de ciclo
  de vida e não executam `findmnt`, `mount` ou chroot reais.

## Fluxo de Uso

```rust
// 1. Valida ambiente (opcional, rápido)
let validation = validate_chroot_environment(&root_mount)?;
if !validation.can_repair_grub() {
    return Err("Ambiente não suporta reparação GRUB");
}

// 2. Cria gerenciador
let mut chroot = ChrootManager::with_session(root_mount, mount_session);

// 3. Prepara (transacional - rollback em falha)
chroot.prepare()?;

// 4. Executa comandos
let result = chroot.execute(&["grub-mkconfig", "-o", "/boot/grub/grub.cfg"], None)?;
if result.exit_code != 0 {
    return Err("grub-mkconfig falhou");
}

// 5. Limpa (sempre, mesmo em erro)
chroot.cleanup()?;
```

## Reparo Automático (Chroot Interno)

O fluxo de **reparo automático** (`TaskManager::spawn_auto_repair`) usa o chroot
internamente sem exigir interação manual:

1. **Montagem do alvo** via plano de montagem construído das escolhas do usuário
2. **Preparação de chroot interno** (task avulsa, geração sentinela `u64::MAX`)
   - Monta pseudo-filesystems no alvo montado
   - Não transiciona a UI para `ChrootActive`
4. **Diagnóstico com chroot** no alvo montado (`run_diagnostic` com `use_chroot=true`)
5. **Seleção de reparador** baseado em achados + escolha do usuário (bootloader)
6. **Execução transacional** (preflight → backup → comandos → validação → commit/rollback)
7. **Limpeza completa** (encerra chroot → desmonta alvo)

O chroot interno roda em task separada com geração sentinela (`STANDALONE_CHROOT_GENERATION = u64::MAX`), não correlacionado com ciclos de chroot da UI. A UI permanece na tela de diagnóstico/progresso durante todo o processo.

### Transacional
- `prepare()` falha → rollback automático dos pseudo-fs montados
- `execute()` timeout → mata processo, drena pipes, retorna `timed_out=true`
- `cleanup()` falha → retorna erro, permite retry
- **Drop** tenta limpeza mas loga warning se não finalizado

### Não Destrutivo
- **Não copia `/etc/resolv.conf`** do host para o target
- **Não usa shell** - execução direta de binário/argumentos
- **Detecta mounts pré-existentes** antes de montar
- **Não desmonta recursos que não criou**

### Sanitização
- Saída (stdout/stderr) passada por `logging::sanitize_output()` antes de logar
- Remove: senhas, tokens, chaves SSH, material LUKS, env vars sensíveis, URLs com credenciais, MAC addresses, UUIDs, usernames
- Logs de execução mostram apenas `binary` e `arg_count`, não argumentos

## Pseudo-Filesystems

| Source | Target | Tipo | Opções |
|--------|--------|------|--------|
| `/dev` | `<root>/dev` | devtmpfs | bind, rbind |
| `/proc` | `<root>/proc` | proc | bind, rbind |
| `/sys` | `<root>/sys` | sysfs | bind, rbind |
| `/run` | `<root>/run` | tmpfs | bind, rbind |

## Testes

Todos os testes usam:
- Diretórios temporários
- **Não montam pseudo-filesystems reais**
- **Não executam chroot real**
- Validação verifica existência de arquivos no filesystem target
- `ChrootCommandResult` testado para estrutura
- Os testes do TaskManager (runtime) usam a fronteira injetável
  `ChrootTaskRunner` com simulador de ciclo de vida; o teste de estrutura da
  task real (`operations_chroot_tests`) usa tempdir e depende de falha sem
  privilégios — executá-lo como root cria e desmonta bind mounts reais
  dentro do tempdir

## Limitações Conhecidas

1. **Timeout de processo**: Após timeout, o processo é morto mas a thread de wait pode não conseguir fazer join limpo
2. **Resolução DNS**: Não configura resolv.conf; use bind mount externo se necessário
3. **Privilégios**: Requer root para montar pseudo-filesystems e executar chroot
3. **Não testado em CI**: Montagem real requer privilégios e não roda em CI padrão