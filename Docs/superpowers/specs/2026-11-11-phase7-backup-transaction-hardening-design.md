# Fase 7 — Hardening do mecanismo de backup, transações e rollback

**Data:** 2026-11-11
**Status:** documento histórico; os itens de aceitação ainda abertos foram
superados pelo design de encerramento de 2026-11-20.
**Escopo:** Fase 7 (Prompt 7A) — sem iniciar a Fase 8.

> **Nota de status (2026-11-20):** o design de encerramento por critérios de
> aceitação [`2026-11-20-phase7-acceptance-closure-design.md`](2026-11-20-phase7-acceptance-closure-design.md)
> substitui este documento nos itens de aceitação que permaneceram em aberto. A
> decisão vigente é manter o módulo fisicamente em `src/backup.rs` nesta diff
> focada em segurança; a ratificação racional abaixo é preservada como
> histórico.

---

## 1. Intenção e porquê

A Fase 7 entregou o mecanismo genérico de transações em `src/backup.rs`, mas a revisão
técnica encontrou lacunas que impedem o módulo de satisfazer a spec da fase:

- o módulo é um arquivo monolítico de 1.375 linhas, contrariando `AGENTS.md` §7;
- comandos são executados sem timeout, contrariando `AGENTS.md` §8;
- a confirmação humana não está vinculada ao plano efetivamente revisado, o que
  enfraquece a garantia central da fase ("Nenhuma transação mutável ocorre sem
  confirmação");
- o journaling é apenas em memória, portanto uma interrupção perde toda a trilha
  de auditoria e impede recuperação;
- o rollback pode terminar em `RolledBack` mesmo tendo falhado, e um erro ao
  *iniciar* um comando abandonava a transação em `Applying` sem restaurar nada.

Além disso, o prompt canônico da fase (`Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md`,
Prompt 7A) exige mais do que o resumo `PHASE7_PLAN.md`: timestamps, restauração
atômica, verificação de integridade e tratamento seguro de symlinks.

O objetivo deste trabalho é fechar esses 10 achados e as lacunas da spec, mantendo
a Fase 7 estritamente genérica: nenhum reparador de bootloader é conectado.

## 2. Contexto verificado

Estado real do repositório conferido em 2026-11-11:

| Item | Realidade verificada |
|---|---|
| Módulo de transações | `cachyos-boot-rescue/src/backup.rs`, 1.375 linhas, exportado como `crate::backup` |
| Exportação | `src/lib.rs:13` (`pub mod backup;`) e `src/lib.rs:26-29` |
| Consumo externo | nenhum — `crate::backup` só é referenciado dentro de `src/lib.rs` |
| Journal | `journal: Mutex<Vec<TransactionEvent>>` (`src/backup.rs:153`), só em memória |
| Timeout | ausente em `apply_step` (`:522`) e `rollback_applied_steps` (`:610`) |
| Execução de comandos | `.output()` bloqueante, idêntico nos dois pontos |
| Tela de revisão | inexistente; `src/ui/screens/` tem 10 telas, nenhuma de transação |
| Baseline | `cargo test --all-targets` → **278 testes, 0 falhas** |

Sobre o baseline: a primeira execução apresentou 31 falhas nos testes de descoberta.
A causa **não foi** defeito de código: o diretório `target/` estava obsoleto e ainda
gravava o `CARGO_MANIFEST_DIR` antigo (`/home/daniel/Projetos/CachyOS-Boot-Rescue/...`),
que deixou de existir quando o projeto foi movido para
`/run/media/daniel/root-cachyOS/@home/daniel/Projetos/CachyOS-Boot-Rescue/...`.
Após forçar a recompilação dos alvos de teste, os 278 testes passam. Nenhuma mudança
de código é necessária para isso.

### 2.1 Documentação de status contraditória

Existem **dois** arquivos de status com conteúdo divergente:

- `CURRENT_STATUS.md` (raiz, modificado, não commitado) — Fase 7 "Em andamento";
  cites 278 testes, mas ainda contém referências a "403+" nas linhas 189, 210 e 248;
  a linha "Conclusão da Fase 7" (249) aparece **antes** da linha "Início da Fase 7" (251).
- `Docs/ai/CURRENT_STATUS.md` (commitado) — Fase 7 "Planejada"; cita "403+ testes".

A contagem real é **278** (196 unitários na lib + 82 de integração), verificada por
`cargo test --all-targets`. O número "403+" nunca foi reproduzível neste branch.

## 3. Objetivos

1. Mover o mecanismo de transações para `src/operations/backup/` e exportá-lo como
   `operations::backup`, eliminando o monolito e satisfazendo `AGENTS.md` §7.
2. Executar **todo** comando de aplicação e de rollback com timeout, limite de saída
   e diagnóstico de processo, satisfazendo `AGENTS.md` §8.
3. Vincular a confirmação ao plano revisado: nenhuma etapa fora do plano, ou com
   caminhos não cobertos pelo backup, pode ser executada.
4. Suportar planos com múltiplas etapas, com uma única confirmação por plano.
5. Tornar o journal durável (JSONL append-only com `fsync`) e permitir recuperar uma
   transação interrompida após reinicialização.
6. Registrar o proprietário (uid/gid) de cada arquivo no manifest e preservá-lo na
   restauração quando possível.
7. Corrigir o fluxo de falha do rollback: `RollingBack → RolledBack` **ou** `Failed`,
   nunca `RolledBack` com rollback incompleto; erro ao iniciar comando também dispara
   rollback.
8. Entregar a tela TUI de revisão do plano, integrada ao `AppState`, sem conectar
   comandos reais de bootloader.
9. Fechar as lacunas de spec adjacentes: timestamps, restauração atômica, verificação
   de hash antes/depois da restauração, tratamento seguro de symlinks e diretórios.
10. Deixar `CURRENT_STATUS.md` e `Docs/ai/CURRENT_STATUS.md` coerentes com o estado
    verificável do repositório.

## 4. Não objetivos

- Não iniciar a Fase 8: nenhum reparador GRUB/Limine/initramfs, nenhum NVRAM.
- Não conectar a tela de revisão a comandos reais de bootloader (explicitamente
  vedado pelo Prompt 7A).
- Não migrar `src/chroot/mod.rs` e `src/discovery/lsblk.rs` para o novo executor
  compartilhado (código já revisado quanto a segurança; ver Riscos).
- Não implementar exclusão automática de backups (ver §8.3).
- Não alterar a API pública de `storage`, `diagnostic`, `discovery` ou `chroot`.

## 5. Anti-objetivos

- **Não enfraquecer pré-condições para fazer testes passarem.** Todo teste novo usa
  diretórios temporários; nenhum toca `/boot`, `/etc`, ESP ou disco real.
- **Não criar atalhos de confirmação.** A confirmação passa a ser um objeto ligado ao
  plano, não um `bool` solto.
- **Não reportar sucesso sem evidência.** Cada afirmação de conclusão neste trabalho
  vem da saída de `cargo test`, `cargo clippy`, `cargo fmt` e `cargo build`.

## 6. Restrições

- `AGENTS.md` §§3, 7, 8, 9, 10, 11, 13.
- MSRV 1.99.0 — pode-se usar `std::fs::FileTimes` (estável desde 1.75) e
  `std::os::unix::fs::chown` (estável desde 1.73) sem dependências novas.
- `serde`, `serde_json`, `chrono` já são dependências; `tempfile` já é dev-dependency.
- Estado da fase limitado aos 10 estados declarados no Prompt 7A — nenhum estado novo.
- Compatibilidade: o único consumidor de `crate::backup` é `src/lib.rs`; a migração do
  caminho não quebra consumidor externo.

## 7. Abordagens consideradas

### 7.1 Estrutura do módulo

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Pasta `src/operations/backup/`** com `mod.rs` + submódulos | Exporta como `operations::backup` (spec Step 2), resolve AGENTS.md §7, cada unidade fica testável isoladamente | `PHASE7_PLAN.md` cita literalmente `src/operations/backup.rs` | **Escolhida** |
| B. Arquivo único `src/operations/backup.rs` | Segue a spec ao pé da letra | Mantém ~1.400 linhas monolíticas → viola AGENTS.md §7, mantém o achadoStandards mais grave | Rejeitada |
| C. Arquivo único + módulos irmãos `backup_*.rs` | Sem subdiretório | API fica espalhada, sem coesão de módulo | Rejeitada |

A exportação `operations::backup` exigida pela spec é satisfeita pelas três opções; a
diferença real é a granularidade interna. A opção A é a única que satisfaz as duas
restrições simultaneamente.

### 7.2 Confirmação e múltiplas etapas

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Uma confirmação por plano** (`Validating → Applying` habilita a etapa seguinte) | Confirma o plano inteiro, que é o que o usuário revisa na tela; mantém os 10 estados da spec; `commit()` exige todas as etapas aplicadas | Uma única confirmação cobre N etapas | **Escolhida** |
| B. Confirmação por etapa (`Validating → AwaitingConfirmation → Applying`) | Máxima granularidade de autorização | Diálogos repetidos; a tela de revisão passa a ser revisada N vezes; ruído de estados | Rejeitada |

### 7.3 Journal durável

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. JSONL append-only com `fsync` por evento** | Resistente a crash por construção; leitura streaming; linha final parcial é detectável e descartável | Exige parser tolerante a linha truncada | **Escolhida** |
| B. JSON único reescrito atomicamente (tmp + rename) | Leitura trivial | Reescreve o histórico inteiro a cada evento; janela de perda maior entre `write` e `rename` | Rejeitada |
| C. JSONL + snapshot periódico | Recuperação rápida | Dois mecanismos para manter e testar; `fsync` por evento já é suficiente | Rejeitada |

### 7.4 Tela de revisão

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Integrada ao `AppState`** (`AppState::TransactionReview`, reducer, `AppCommand`) | Alcançável pelo fluxo, testável no reducer, consistente com as telas existentes | Toca em `app/state.rs`, `app/commands.rs`, `app/reducer.rs`, `ui/screens/mod.rs` | **Escolhida** |
| B. Componente isolado, sem estado na app | Menor invasão | Tela inalcançável pelo fluxo; não atende "tela de revisão na TUI" | Rejeitada |

### 7.5 Escopo além dos 10 achados

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Incluir timestamps, restauração atômica, verificação de hash e symlinks seguros** | Fecha 4 lacunas que o Prompt 7A exige e que hoje estão documentadas como limitação | Amplia o trabalho | **Escolhida** |
| B. Apenas os 10 achados | Escopo mínimo | Deixa o Prompt 7A incompleto e mantém limitações de segurança conhecidas | Rejeitada |

## 8. O desenho

### 8.1 Layout do módulo

```
cachyos-boot-rescue/src/operations/backup/
├── mod.rs        API pública, re-exports, orquestração do ciclo de vida
├── types.rs      TransactionState, RepairStep, RepairPlan, Precondition, RiskLevel,
│                 RollbackInstruction, BackupManifest, BackupFileRecord, FileOwner,
│                 RollbackResult, ConfirmationDialog, TransactionEvent(+Type)
├── plan.rs       create_repair_plan, validação do plano, fingerprint do plano
├── manifest.rs   criação do backup e restauração (hash, perms, owner, times, symlink)
├── journal.rs    journal durável JSONL + recuperação de transação interrompida
├── exec.rs       execução de comando com timeout e limite de saída
└── rollback.rs   rollback de etapas, classificação de falhas, restauração
```

Reexports em `src/operations/mod.rs` e `src/lib.rs`:

```rust
// src/lib.rs
pub mod operations;               // já existe
pub use crate::operations::backup::{ /* tipos públicos */ };
// src/operations/mod.rs
pub mod backup;
```

`src/backup.rs` é removido. `pub mod backup;` some de `src/lib.rs` — nenhum consumidor
externo quebra (verificado por grep em todo o repositório).

### 8.2 Máquina de estados

Estados: os 10 declarados no Prompt 7A, sem adições.

```
Planned ──► PreflightPassed ──► BackedUp ──► AwaitingConfirmation
                                                    │
                                    ┌───────────────┴───────────────┐
                                    ▼                               ▼
                                Applying ◄──── Validating ────► Committed
                                    │             │
                                    └─────┬───────┘
                                          ▼
                                    RollingBack ──► RolledBack
                                          │
                                          └──► Failed
```

Transições válidas (extensão de `is_valid_transition`):

| De | Para | Condição adicional |
|---|---|---|
| `Planned` | `PreflightPassed` | — |
| `PreflightPassed` | `BackedUp` | — |
| `BackedUp` | `AwaitingConfirmation` | — |
| `AwaitingConfirmation` | `Applying` | — |
| `Applying` | `Validating` | — |
| `Validating` | `Applying` | **nova** — há etapa pendente |
| `Validating` | `Committed` | **nova** — todas as etapas aplicadas |
| `AwaitingConfirmation`/`Applying`/`Validating` | `RollingBack` | — |
| `RollingBack` | `RolledBack` | **nova** — rollback completo |
| `RollingBack` | `Failed` | **nova** — rollback incompleto |
| qualquer | `Failed` | — |

### 8.3 Confirmação vinculada ao plano

O ponto central: `apply_step` deixa de receber um `&RepairStep` arbitrário e passa a
receber o **id** da etapa.

```rust
pub fn apply_step(&mut self, step_id: &str) -> Result<()>;
```

Consequências estruturais:

1. A etapa é resolvida por id dentro de `self.repair_plan.steps`. Um id inexistente
   é erro — não há como aplicar algo fora do plano.
2. Todo caminho de `step.affected_paths` precisa existir como chave em
   `backup_manifest.files`; caso contrário, a etapa é recusada com erro explícito
   ("caminho não incluído no backup").
3. A confirmação guarda o *fingerprint* do plano no momento em que foi concedida:

```rust
pub struct PlanFingerprint(u64);   // hash sobre plan_id + etapas + comandos + caminhos + risco
```

`apply_step` recalcula o fingerprint e compara. Divergência → recusa.

4. `ConfirmationDialog` passa a carregar o fingerprint e o plano, e a expõe à TUI:

```rust
pub struct ConfirmationDialog {
    pub confirmed: Option<bool>,
    pub message: String,
    pub plan: RepairPlan,
    pub fingerprint: PlanFingerprint,
}
```

5. `record_confirmation(false)` (recusa) mantém a transação parada em
   `AwaitingConfirmation`, de onde `request_rollback` é permitido.

### 8.4 Journal durável

Formato: JSONL, um evento por linha, em `<backup_root>/journal.jsonl`.

```rust
#[derive(Serialize, Deserialize)]
pub struct JournalRecord {
    pub seq: u64,
    pub session_id: String,
    pub event_type: TransactionEventType,
    pub state: TransactionState,
    pub timestamp: String,     // RFC 3339 (chrono)
    pub message: String,
}
```

- `TransactionEventType` e `TransactionState` passam a derivar `Serialize`/`Deserialize`.
- Cada gravação: `write_all` da linha + `sync_data()` (fsync). Ordem garantida pela
  sequência monotônica `seq`.
- O manifest também é persistido (`<backup_root>/manifest.json`) para que a
  recuperação consiga restaurar os arquivos.
- Recuperação:

```rust
pub struct RecoveredTransaction {
    pub session_id: String,
    pub state: TransactionState,
    pub events: Vec<JournalRecord>,
    pub applied_step_ids: Vec<String>,
    pub manifest: Option<BackupManifest>,
}

impl Transaction {
    pub fn recover(session_id: &str, backup_root: &Path) -> Result<RecoveredTransaction>;
    pub fn resume(recovered: RecoveredTransaction, backup_root: PathBuf) -> Transaction;
}
```

Tolerância a crash: a última linha pode estar truncada; linhas com JSON inválido
no **fim** do arquivo são descartadas com aviso; JSON inválido no meio do arquivo é
erro (indica corrupção, não interrupção).

`resume()` devolve uma transação no estado recuperado, com o manifest carregado e as
etapas já aplicadas registradas, para que `request_rollback` funcione após a
reinicialização.

### 8.5 Manifest: proprietário, timestamps, symlinks e diretórios

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileOwner { pub uid: u32, pub gid: u32 }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupEntryKind { File, Directory, Symlink }

pub struct BackupFileRecord {
    pub hash: Option<Vec<u64>>,          // só para File
    pub size: u64,
    pub perms: String,                   // octal
    pub owner: Option<FileOwner>,        // uid/gid do original
    pub mtime: Option<SystemTime>,
    pub atime: Option<SystemTime>,
    pub kind: BackupEntryKind,
    pub link_target: Option<PathBuf>,    // destino literal, para Symlink
    pub resolved_path: Option<PathBuf>,  // caminho canônico quando difere do declarado
    pub backup_relative_path: PathBuf,
    pub existed_before: bool,
}
```

Regras:

- **Symlink** — detectado com `symlink_metadata` (não segue o link). O conteúdo
  apontado **nunca** é copiado; o manifest registra apenas o destino literal. Na
  restauração, o link é recriado com `std::os::unix::fs::symlink`.
- **Diretório** — registrado com hash `None`; o conteúdo não é copiado
  recursivamente (limitação mantida e documentada). Na restauração, as permissões
  são reaplicadas e o diretório **não** é removido. Corrige o defeito atual em que
  um diretório em `affected_paths` era sempre reportado como "backup não encontrado".
- **Symlink em diretório pai** — o componente final não é seguido; a resolução do
  pai é registrada em `resolved_path` quando difere do caminho declarado, de modo que
  a tela de revisão mostre exatamente o que será tocado.
- **Proprietário** — `uid`/`gid` via `MetadataExt`. Na restauração, `chown` é
  aplicado somente quando `euid == 0`; caso contrário, a restauração registra um
  aviso em `RollbackResult.warnings` e **não** é considerada falha.

### 8.6 Execução de comandos com timeout

Novo executor compartilhado em `src/runtime/exec.rs`:

```rust
pub struct CommandOutcome {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

pub fn execute_with_timeout(
    binary: &str,
    args: &[String],
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<CommandOutcome>;
```

- Timeout padrão: **60 s** por comando, no mesmo patamar do `ChrootConfig` atual.
  Configurável por transação via `Transaction::with_command_timeout(Duration)`.
- Timeout → processo morto, `timed_out = true`, tratado como falha da etapa.
- Saída truncada em 1 MiB (mesmo limite do `lsblk`), para não crescer sem limite.
- **Elimina a duplicação** apontada pela heurística: `apply_step` e
  `rollback_applied_steps` passam a chamar o mesmo executor.

### 8.7 Fluxo de falha e rollback

`apply_step` passa a ter um único caminho de erro, cobrindo os três casos:

| Caso | Comportamento novo |
|---|---|
| Comando terminou com status ≠ 0 | rollback → `RollingBack` → `RolledBack` ou `Failed`; erro original preservado |
| Comando não pôde ser **iniciado** (spawn falhou) | idem — hoje retorna sem rollback e deixa a transação em `Applying` |
| Comando excedeu o timeout | idem — hoje bloqueia indefinidamente |

`request_rollback`:

```
request_rollback(original_error)
├── try_transition(RollingBack)
├── perform_rollback()
│   ├── rollback_applied_steps()   // comandos de rollback, ordem reversa
│   └── restore_from_backup()      // restauração atômica + verificação de hash
├── se result.success  → try_transition(RolledBack)
└── se result.failed   → try_transition(Failed)   // e a mensagem lista o que não foi revertido
```

`RollbackResult` ganha `warnings: Vec<String>` para casos não-fatais (ownership sem
privilégio, por exemplo).

### 8.8 Restauração atômica e verificada

Ordem da restauração de um arquivo:

1. Verificar que o backup existe e que o hash do arquivo de backup confere com o
   hash registrado no manifest. Divergência → o caminho vai para `failed_paths`
   (**não** se restaura conteúdo potencialmente corrompido) e a transação termina
   em `Failed`.
2. Copiar o conteúdo para um arquivo temporário no **mesmo diretório** do destino
   (`.cbr-restore-<session>-<n>.tmp`), fazer `sync_all`.
3. `fs::rename` do temporário sobre o destino — atômico no mesmo sistema de arquivos.
4. Reaplicar permissões, proprietário (se `euid == 0`) e timestamps.
5. Recalcular o hash do arquivo restaurado e comparar com o do manifest. Divergência
   → `failed_paths`.

### 8.9 Política de retenção

O Prompt 7A exige definir a política de retenção e **nunca** apagar backup
automaticamente durante uma recuperação em andamento. Implementação:

- Nenhuma exclusão automática de backup é implementada na Fase 7.
- `Transaction` nunca remove o próprio backup enquanto a transação existe.
- A política é declarada e **calculada**, não aplicada:

```rust
pub struct BackupRetentionPolicy { pub max_age_days: u32, pub max_backups: usize }
impl BackupRetentionPolicy {
    pub fn candidates_to_remove(&self, backups: &[BackupInfo]) -> Vec<PathBuf>;
}
```

`candidates_to_remove` é uma função pura: devolve a lista de candidatos e **não
apaga nada**. A remoção efetiva fica para a Fase 9, com operação destrutiva
explícita. A política fica documentada em `Docs/safety/BACKUP_POLICY.md` (novo).

### 8.10 Tela TUI de revisão

`src/ui/screens/transaction_review.rs`, integrada ao fluxo:

- `AppState::TransactionReview { return_to: Box<AppState> }` — guarda o estado de
  origem para voltar ao cancelar.
- `AppCommand::ShowTransactionReview { plan: RepairPlan }` — o reducer guarda o
  plano em `SharedData.repair_plan` e entra na tela.
- `AppCommand::ConfirmTransaction` / `AppCommand::CancelTransaction` — o reducer
  volta ao `return_to`; a confirmação é registrada na transação compartilhada
  (`SharedData.transaction`).
- `SharedData` ganha `repair_plan: Option<RepairPlan>` e `transaction: Option<Transaction>`.
  `AppModel` não deriva `Clone`, e `Transaction` também não precisa derivá-lo — sem
  impacto na arquitetura.

Conteúdo da tela (critério de aceitação "Um plano mostra exatamente os caminhos e
operações que pretende alterar"):

- título e descrição do plano;
- para cada etapa: id, descrição, nível de risco, caminhos afetados, comandos
  (binário + argumentos), pré-condição e instrução de rollback;
- rodapé: `y` confirma, `Esc` cancela, `j/k` navega entre etapas.

Por decisão do Prompt 7A ("sem conectar ainda comandos reais de bootloader"),
**nada no fluxo da app produz um `RepairPlan` na Fase 7**. A tela e os comandos
existem e são cobertos por testes; a Fase 8 é que vai despachar
`ShowTransactionReview` a partir dos reparadores.

### 8.11 Correção da documentação de status

- `CURRENT_STATUS.md` (raiz): Fase 7 com estado coerente e único; contagem de
  testes igual à verificada; linhas de registro em ordem cronológica; remoção das
  referências residuais a "403+".
- `Docs/ai/CURRENT_STATUS.md`: mesma contagem e mesmo estado da Fase 7.
- `Docs/modules/backup.md`: reescrito para a nova API (caminho do módulo, fingerprint,
  journal durável, owner/timestamps/symlink, timeouts, fluxo de rollback).
- Novos: `Docs/safety/BACKUP_POLICY.md`, `Docs/safety/ROLLBACK.md`,
  `Docs/safety/DESTRUCTIVE_OPERATIONS.md`.
- `Docs/architecture/ERROR_HANDLING.md`: novos erros e semântica de rollback.

## 9. Estratégia de testes (TDD)

Todo código novo é escrito com o teste **antes** (ciclo RED → GREEN → REFACTOR),
assistido por `test-driven-development`. Testes unitários inline nos submódulos +
testes de integração em `cachyos-boot-rescue/tests/backup_tests.rs` (binário
separado, conforme "Agente 2" do Prompt 7A).

Todos os testes usam `tempfile::tempdir()`. **Nenhum** teste toca `/boot`, `/etc`,
ESP ou disco real.

| # | Comportamento verificado | Onde |
|---|---|---|
| 1 | `apply_step` com id inexistente é recusado | `backup/mod.rs` |
| 2 | `apply_step` com caminho não coberto pelo backup é recusado | `backup/mod.rs` |
| 3 | `apply_step` sem confirmação `Some(true)` é recusado | `backup/mod.rs` |
| 4 | fingerprint divergente é recusado | `backup/plan.rs` |
| 5 | 2ª e 3ª etapas executam após `Validating → Applying` | `backup/mod.rs` |
| 6 | `commit()` falha se ainda houver etapa pendente | `backup/mod.rs` |
| 7 | spawn error dispara rollback e termina em `Failed` | `backup/mod.rs` |
| 8 | comando com timeout é morto e dispara rollback | `runtime/exec.rs` |
| 9 | rollback com falha termina em `Failed`, não `RolledBack` | `backup/rollback.rs` |
| 10 | journal sobrevive a reabertura e a linha truncada é descartada | `backup/journal.rs` |
| 11 | `recover()` devolve estado e etapas aplicadas | `backup/journal.rs` |
| 12 | `resume()` permite rollback após interrupção | `backup/journal.rs` |
| 13 | manifest registra uid/gid do original | `backup/manifest.rs` |
| 14 | restauração reaplica owner quando root | `backup/manifest.rs` |
| 15 | restauração sem privilégio gera aviso, não falha | `backup/manifest.rs` |
| 16 | timestamps preservados na restauração | `backup/manifest.rs` |
| 17 | symlink não tem conteúdo copiado e é recriado no rollback | `backup/manifest.rs` |
| 18 | diretório em `affected_paths` não vira falha no rollback | `backup/manifest.rs` |
| 19 | hash divergente impede a restauração | `backup/manifest.rs` |
| 20 | restauração é atômica (rename) | `backup/manifest.rs` |
| 21 | `candidates_to_remove` é puro e não apaga nada | `backup/plan.rs` |
| 22 | tela de revisão renderiza caminhos e comandos do plano | `ui/screens/transaction_review.rs` |
| 23 | `y` confirma, `Esc` cancela e o reducer volta ao estado de origem | `app/reducer.rs` |
| 24 | comando de rollback também respeita o timeout | `backup/rollback.rs` |
| 25 | timeout configurável por transação é respeitado | `runtime/exec.rs` |

Verificação final: `cargo fmt --check`, `cargo clippy --all-targets --all-features
-- -D warnings`, `cargo test --all-targets`, `cargo build --locked`.

## 10. Riscos e limitações aceitas

| Risco | Mitigação |
|---|---|
| `src/chroot/mod.rs` e `src/discovery/lsblk.rs` mantêm executores próprios | Documentado como pendência; não migrados por já serem código revisado quanto a segurança. Fase 8 pode unificar. |
| `chown` exige privilégio | Aplicado só com `euid == 0`; caso contrário vira aviso, não falha de rollback |
| Diretórios não são copiados recursivamente | Mantido como limitação documentada (era limitação antes) |
| Tela de revisão sem gatilho no fluxo | Exigência do Prompt 7A ("sem conectar ainda comandos reais de bootloader"); a Fase 8 conecta |
| `SystemTime` serializado em JSON | Convertido para RFC 3339 via `chrono` no journal; no manifest, serializado como epoch + nanos |
| Mudança de caminho `crate::backup` → `operations::backup` | Afeta apenas `src/lib.rs`; verificado por grep que não há outros consumidores |

## 11. O que fica para o implementador

Decisões já tomadas neste documento (não precisam ser reabertas): layout do módulo,
conjunto de transições, formato do journal, modelo de confirmação, escopo do
rollback, formato do manifest, tela TUI integrada, política de retenção declarada.

O implementador ainda precisa decidir, guided by estas regras:

- nomes exatos das funções auxiliares internas (por exemplo, o nome do helper que
  calcula o hash do conteúdo);
- se os testes unitários ficam inline em cada submódulo ou em um `tests.rs` interno
  do diretório — **preferência**: inline, seguindo o padrão atual do repositório;
- a divisão exata entre `manifest.rs` e `rollback.rs` quando houver um método que
  serve aos dois — **preferência**: `manifest.rs` para backup/restauração de
  arquivos, `rollback.rs` para orquestração de rollback e classificação de falhas.

## 12. Sequência de execução

1. `src/runtime/exec.rs` + testes (timeout, limite de saída) — base da auditoria.
2. `src/operations/backup/types.rs` + `plan.rs` + testes (tipos, fingerprint, validação).
3. `src/operations/backup/manifest.rs` + testes (backup, owner, times, symlink, dir).
4. `src/operations/backup/journal.rs` + testes (journal durável, recuperação).
5. `src/operations/backup/rollback.rs` + testes (rollback, classificação de falha).
6. `src/operations/backup/mod.rs` — orquestração, estado, confirmação, `apply_step`.
7. Migração de `src/lib.rs` / `src/operations/mod.rs`; remoção de `src/backup.rs`.
8. `src/ui/screens/transaction_review.rs` + integração no `app/` + testes.
9. `tests/backup_tests.rs` — falhas injetadas por estado (Prompt 7A, Agente 2).
10. Documentação (`CURRENT_STATUS.md`, `Docs/ai/CURRENT_STATUS.md`,
    `Docs/modules/backup.md`, `Docs/safety/*`, `Docs/architecture/ERROR_HANDLING.md`).
11. `graphify update .` para manter o grafo de conhecimento atualizado.
12. Verificação final completa + revisão de código.
