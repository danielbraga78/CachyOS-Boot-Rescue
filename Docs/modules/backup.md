# Módulo Backup — Transações, Confirmação e Rollback

## Visão geral

O módulo genérico de backup e transações implementa o ciclo de segurança da Fase
7:

1. validar o plano e o ambiente;
2. criar e verificar um backup local;
3. revisar e confirmar explicitamente o plano;
4. aplicar uma etapa por vez;
5. validar o resultado;
6. restaurar somente o escopo aplicado quando uma reversão é necessária.

O módulo é agnóstico de bootloader. GRUB, Limine, systemd-boot e initramfs
consumem a mesma API, mas nenhum reparador real está conectado nesta fase.

A implementação permanece fisicamente em
[`cachyos-boot-rescue/src/backup.rs`](../../cachyos-boot-rescue/src/backup.rs) e
é exposta como `cachyos_boot_rescue::operations::backup`. Os principais tipos
também são reexportados na raiz da crate.

## Garantias de segurança

- **Identificar antes de modificar:** preflight tipado é obrigatório.
- **Preservar antes de substituir:** o backup é verificado antes de cada etapa.
- **Confirmar antes de executar:** a confirmação é vinculada ao plano revisado.
- **Validar depois de aplicar:** uma etapa mutável exige validação posterior.
- **Restaurar em caso de falha:** o rollback automático cobre falhas parciais.
- **Escrever antes de mutar:** o marker `recovery-state.json` registra a fase antes de qualquer comando ou restauração.
- **Não tocar etapas futuras:** o rollback usa somente etapas aplicadas.
- **Não sobrescrever divergências:** uma alteração externa é preservada.
- **Não reabrir estado terminal:** a recuperação exige uma ação explícita.

Os contratos de segurança estão detalhados em
[`Docs/safety/BACKUP_POLICY.md`](../safety/BACKUP_POLICY.md),
[`Docs/safety/ROLLBACK.md`](../safety/ROLLBACK.md) e
[`Docs/safety/DESTRUCTIVE_OPERATIONS.md`](../safety/DESTRUCTIVE_OPERATIONS.md).

## API principal

```rust
let mut tx = Transaction::new(plan, None);
let mut tx = Transaction::with_backup_root(plan, None, private_root);

tx.run_preflight()?;                  // Planned -> PreflightPassed
tx.create_backup()?;                  // PreflightPassed -> BackedUp
let dialog = tx.request_confirmation("Aplicar este plano?")?;
tx.record_confirmation(dialog.fingerprint, true)?;
// AwaitingConfirmation -> Applying -> Validating
tx.apply_step("step-id")?;
let rollback = tx.last_rollback_result(); // resultado mais recente, se houve rollback
tx.commit()?;                         // Validating -> Committed
```

`with_backup_root` permite confine os artefatos a um diretório controlado. A
raiz deve ser um diretório real e privado; o módulo não corrige permissões de
uma raiz preexistente. Veja a
[política de backup](../safety/BACKUP_POLICY.md).

## `RepairPlan` e `RepairStep`

```rust
pub struct RepairPlan {
    pub plan_id: String,
    pub title: String,
    pub description: String,
    pub steps: Vec<RepairStep>,
    pub global_preconditions: Vec<Precondition>,
    pub authorized_roots: Vec<PathBuf>,
}

pub struct RepairStep {
    pub id: String,
    pub description: String,
    pub affected_paths: Vec<PathBuf>,
    pub commands: Vec<Vec<String>>,
    pub precondition: Option<Precondition>,
    pub risk_level: RiskLevel,
    pub rollback: Option<RollbackInstruction>,
    pub validation: Option<StepValidation>,
}
```

Cada comando é uma lista `[executável, argumentos...]`. Ele é executado sem
shell: `std::process::Command` recebe o executável e cada argumento separadamente.

`create_repair_plan` gera um `plan_id` UUID e aceita raízes autorizadas
explícitas. `validate_repair_plan` é executado no início do preflight.

### Regras de plano

O preflight recusa:

- IDs de etapa vazios ou duplicados;
- etapa mutável sem `validation: Some(...)`;
- plano mutável sem raiz autorizada;
- caminho relativo ou com componente `..`;
- caminho afetado ou `restore_path` fora das raízes autorizadas;
- symlink no ancestral do caminho que escape da raiz;
- `restore_path` não coberto pelos `affected_paths` da etapa;
- caminhos afetados sobrepostos, iguais, ancestrais ou descendentes;
- requisitos contraditórios para o mesmo caminho.

A contenção canonicaliza a raiz autorizada e o ancestral existente mais próximo
do candidato, sem seguir o componente final. Isso impede escape por symlink no
diretório pai.

## Pré-condições tipadas

```rust
pub enum PreflightRequirement {
    PathExists { path: PathBuf },
    PathAbsent { path: PathBuf },
    CommandExists { command: String },
    MountPoint { path: PathBuf },
    WritablePath { path: PathBuf },
    FreeSpace { path: PathBuf, minimum_bytes: u64 },
}
```

| Requisito | Verificação |
|---|---|
| `PathExists` | `symlink_metadata` encontra o caminho; symlink quebrado ainda existe |
| `PathAbsent` | `symlink_metadata` retorna `NotFound` |
| `CommandExists` | busca no `PATH` ou caminho explícito e exige modo executável |
| `MountPoint` | compara o caminho exato com `/proc/self/mountinfo` |
| `WritablePath` | verifica escrita efetiva no ancestral existente e filesystem não somente leitura |
| `FreeSpace` | compara `f_bavail * f_frsize` com o mínimo solicitado |

`Precondition` e `StepValidation` possuem `description` e `requirements`.
`evaluate_requirement` e `evaluate_validation` são públicos para inspeção e
testes.

As pré-condições globais e da etapa são verificadas no preflight. A
pré-condição específica da etapa é verificada novamente imediatamente antes dos
comandos.

## Confirmação e fingerprint

`request_confirmation` move `BackedUp` para `AwaitingConfirmation`, registra
`ConfirmationRequested` e retorna uma `ConfirmationDialog` com o plano e seu
fingerprint. Abrir o diálogo não autoriza a execução.

`record_confirmation(fingerprint, confirmed)`:

- exige o estado `AwaitingConfirmation`;
- recusa se o fingerprint não corresponde ao plano atual;
- registra `ConfirmationGiven` somente depois de uma resposta explícita;
- armazena a autorização somente quando `confirmed == true`.

`apply_step` recalcula o fingerprint e exige
`confirmation == Some(true)` e o fingerprint aprovado. Uma alteração do plano
após a revisão exige nova confirmação.

O fingerprint de confirmação é interno ao processo. Ele não é o checksum de
conteúdo `fnv1a64:` e não deve ser tratado como autenticação criptográfica.
Uma transação recuperada sempre exige nova confirmação antes de aplicar
comandos.

## Estados

| Estado | Significado |
|---|---|
| `Planned` | plano criado; preflight ainda não concluído |
| `PreflightPassed` | plano e pré-condições verificados |
| `BackedUp` | backup válido criado; confirmação ainda não solicitada |
| `AwaitingConfirmation` | diálogo aberto; nenhuma autorização concedida ainda |
| `Applying` | comandos da próxima etapa em execução |
| `Validating` | etapa aplicada e validada; próxima etapa ou commit |
| `Committed` | plano concluído com sucesso |
| `RollingBack` | rollback em andamento |
| `RolledBack` | todo o escopo aplicável foi revertido |
| `Failed` | rollback ou outra operação ficou incompleto |

As transições passam por `try_transition`, que valida o par de estados e registra
o evento correspondente no journal. A fase de recuperação é mantida em um
marker separado, `recovery-state.json`, para que uma falha de append do journal
não deixe o estado durável ambiguo. O marker usa `RECOVERY_STATE_VERSION = 1`,
é gravado atomicamente com modo `0600` e registra `Applying`, `RollingBack`,
`RolledBack`, `Failed` ou `Committed`.

## Backup e integridade

`create_backup` exige que a transação esteja em `PreflightPassed` e valida a raiz
privada antes de qualquer escrita. Cobre os `affected_paths` de todas as etapas.
Para cada arquivo regular:

1. calcula o hash FNV-1a 64 por streaming;
2. copia para um arquivo temporário regular com modo `0600`;
3. sincroniza a cópia;
4. compara o hash da cópia com o da origem;
5. publica por `rename` e sincroniza o diretório.

O checksum persistido usa o formato `fnv1a64:<16 hex minúsculos>`. Ele detecta
corrupção acidental, mas não é um MAC criptográfico; a raiz privada é a
fronteira de confiança.

Antes de executar os comandos de uma etapa, `apply_step` verifica novamente cada
backup necessário:

- o caminho relativo deve permanecer sob a raiz da transação;
- a cópia deve ser um arquivo regular, não um symlink;
- o hash deve coincidir com o manifest.

Falha nessa verificação impede qualquer comando da etapa.

### Registro persistido

```rust
pub struct BackupFileRecord {
    pub hash: Option<String>,
    pub size: u64,
    pub perms: String,
    pub owner: Option<FileOwner>,
    pub mtime: Option<SystemTime>,
    pub atime: Option<SystemTime>,
    pub kind: BackupEntryKind,
    pub link_target: Option<PathBuf>,
    pub backup_relative_path: PathBuf,
    pub existed_before: bool,
    pub last_observed_state: Option<PathState>,
}
```

`backup_relative_path` é relativo e começa com `files/`. O manifest não inclui
o conteúdo dos arquivos.

`PathState` distingue `Missing`, `File`, `Directory` e `Symlink`. Para arquivos
e diretórios, inclui hash/tamanho ou modo e proprietário; para symlink, inclui o
destino literal. O estado observado é persistido atomicamente após os comandos
e antes do evento `StepApplied`.

## Aplicação e validação

`apply_step` aceita somente a próxima etapa do plano. Antes dos comandos, ele:

1. bloqueia reaplicação de uma etapa possivelmente parcial recuperada;
2. valida o estado e o fingerprint;
3. exige backup e confirmação;
4. confirma a ordem da etapa;
5. verifica a integridade dos backups necessários;
6. reexecuta a pré-condição da etapa.

A etapa é incluída em `applied_step_ids` e o marker `recovery-state.json` é
gravado com `Applying` antes do evento durável `StepStarted` e de qualquer
comando. A falha da gravação do marker impede a execução do comando. Se o
append do journal falhar depois dessa escrita, a etapa permanece no escopo
conservador e o rollback é tentado; a lista persistida não é apagada.

Depois dos comandos, o estado observado é capturado. A validação posterior é
executada antes da transição para `Validating`.

Falha de spawn, exit code, timeout ou validação dispara rollback automático e
preserva o erro original. O resultado permanece disponível por
`last_rollback_result()`; falhas do journal ou do rollback são agregadas ao erro
primário sem substituí-lo.

## Rollback

O escopo é a união dos `affected_paths` das etapas aplicadas, não o manifest
inteiro. Caminhos exclusivos de etapas futuras não são restaurados nem
removidos.

Antes de restaurar cada caminho, o módulo compara o estado atual com
`last_observed_state`. Quando não existe estado observado, compara com o estado
original. Se a comparação com o estado observado falhar, o estado original
reconstruído a partir do manifest é verificado uma vez: um destino já igual ao
estado original é tratado como restaurado e não é sobrescrito. Qualquer outra
diferença é fatal para o rollback:

- o conteúdo atual é preservado;
- o caminho entra em `failed_paths` com o motivo;
- a transação termina em `Failed`.

A restauração de arquivo usa um temporário no mesmo diretório e `rename`; o hash
do backup é verificado antes da cópia e o hash restaurado depois. Proprietário,
permissões e timestamps são reaplicados. Symlinks são recriados pelo destino
literal, sem seguir o alvo. Comandos arbitrários de rollback não são presumidos
idempotentes; a retomada idempotente acima cobre apenas a restauração de
arquivos.

O fluxo completo e a ação após `Failed` estão em
[`Docs/safety/ROLLBACK.md`](../safety/ROLLBACK.md).

## Journal e recuperação

`plan.json` e `manifest.json` são gravados atomicamente. `journal.jsonl` é
append-only, usa sequência monotônica, timestamp RFC 3339 e `sync_data()` por
evento. Cada registro usa `BACKUP_FORMAT_VERSION`.

`recovery-state.json` é o marker write-ahead da fase mutável. Ele tem formato
próprio (`format_version = 1`), modo `0600`, `session_id`, `phase`,
`applied_step_ids` e `updated_at` RFC 3339. A gravação usa arquivo temporário
exclusivo, `fsync`, `renameat` relativo ao descritor da raiz e `fsync` do
diretório; a leitura usa `openat(..., O_NOFOLLOW)` e exige arquivo regular.

```rust
let recovered = Transaction::recover(&backup_root)?;
let mut tx = Transaction::resume(&backup_root)?;
```

- `recover` inspeciona sem executar comandos.
- `resume` em `BackedUp`/`AwaitingConfirmation` exige nova confirmação.
- `resume` em `Applying`/`Validating` bloqueia reexecução e permite rollback.
- `resume` em `RollingBack` permite concluir o rollback.
- `resume` em estados terminais ou pré-transacionais é recusado.

A reconciliação do marker com o journal é exhaustiva:

| Marker | Journal | Estado recuperado | Operação permitida |
|---|---|---|---|
| ausente | ausente/legado | estado do journal | conforme o journal |
| `Applying` | não terminal | `Applying` | somente rollback explícito |
| `RollingBack` | não terminal | `RollingBack` | somente rollback explícito |
| `Applying`/`RollingBack` | terminal | estado terminal do journal | nenhuma operação mutável |
| terminal | não terminal ou mesmo terminal | estado terminal do marker | nenhuma operação mutável |
| terminal diferente | terminal diferente | erro | intervenção manual |

As listas de etapas são prefixos válidos do plano. Quando o marker existe, sua
lista não pode ser menor que a do journal; o marker pode incluir a etapa
corrente ainda não journalizada e essa lista conservadora é usada no rollback.
Marker de outra sessão, versão incompatível, symlink ou prefixo inválido é
erro. Somente a última linha truncada do journal é tolerada; JSON inválido no
meio, sequência não monotônica, versão incompatível ou manifest de outra
sessão continuam sendo erros.

## Comandos e limites

Cada comando externo tem timeout padrão de 60 segundos, configurável por
`with_command_timeout`. A captura de stdout e stderr é limitada a 1 MiB por
fluxo. No timeout, o grupo de processos do comando é encerrado; um descendente
que mantenha um pipe herdado aberto não pode bloquear a transação além do
limite. Argumentos não são registrados em log e stderr é sanitizado antes de
entrar em erros ou no journal. O módulo não eleva privilégios; os comandos usam
as permissões do processo atual.

## Retenção

`BackupRetentionPolicy::candidates_to_remove` calcula candidatos por idade e
quantidade. Ela nunca remove arquivos e exclui backups `in_progress`. A limpeza
manual é destrutiva e está fora da Fase 7.

## Limitações conhecidas

- Diretórios não são copiados recursivamente; liste cada arquivo necessário.
- Timestamps de symlinks não são restaurados.
- O backup é local; não há destino remoto.
- Não há expurgo automático.
- Um comando arbitrário pode escrever fora de `authorized_roots`; a revisão
  humana dos argumentos é necessária.
- `plan.json` persiste os argumentos literais para revisão e recuperação; um
  reparador não deve colocar senhas, chaves ou tokens em argumentos de comando.
- O módulo permanece um arquivo grande nesta diff de segurança.
- A Fase 7 não contém reparadores reais nem validação em hardware.

## Testes

No checkpoint final de 20/11/2026, `cargo test --all-targets` registrou **348
testes nos alvos, 0 falhas**, incluindo 54 testes externos da Fase 7 e 28 testes
unitários do módulo de backup.

A suíte externa de falhas injetadas está em
[`cachyos-boot-rescue/tests/backup_tests.rs`](../../cachyos-boot-rescue/tests/backup_tests.rs).
Ela usa a API pública e apenas `tempfile::tempdir()`.

Cobertura externa inclui:

- escape de raiz e symlink no ancestral;
- requisitos contraditórios e paths sobrepostos;
- backup ausente, adulterado ou substituído por symlink;
- falha de spawn, exit code, timeout, descendentes do comando e validação;
- preservação do erro primário e sanitização de segredos;
- estado observado durável;
- escopo parcial do rollback;
- divergência externa;
- recuperação em cada estado relevante;
- corrupção de journal e manifest;
- restauração de permissões.

Os testes unitários de `src/backup.rs` cobrem a máquina de estados, restauração
atômica, symlinks, timestamps, proprietário, retenção e fluxos internos. Nenhum
teste toca disco real, ESP, `/boot`, `/etc` ou NVRAM.

## Schemas persistidos

- [`repair-plan.schema.json`](../schemas/backup/repair-plan.schema.json)
- [`backup-manifest.schema.json`](../schemas/backup/backup-manifest.schema.json)
- [`journal-record.schema.json`](../schemas/backup/journal-record.schema.json)
- [`recovery-state.schema.json`](../schemas/backup/recovery-state.schema.json)

Os schemas usam JSON Schema Draft 2020-12 e correspondem aos nomes e valores
persistidos pelo `serde`.
