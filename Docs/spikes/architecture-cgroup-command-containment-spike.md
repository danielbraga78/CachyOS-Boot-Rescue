---
title: "Contenção de comandos em cgroup v2"
category: "Architecture & Design"
status: "🟢 Complete"
priority: "High"
timebox: "1 day"
created: 2026-11-20
updated: 2026-11-20
owner: "OpenCode"
tags: ["technical-spike", "architecture", "linux", "cgroup", "security"]
---

# Contenção de comandos em cgroup v2

## Summary

**Spike Objective:** verificar se um processo sem privilégios pode criar um cgroup v2
filho em sua própria subárvore delegável, mover um comando antes do `exec`,
eliminar um descendente que chamou `setsid()` e confirmar `populated 0` antes de
remover o cgroup.

**Why This Matters:** o executor atual usa `kill(-pgid)` como se fosse uma
fronteira recursiva. Um descendente que troca de sessão ou grupo de processos
pode continuar mutando o sistema depois do timeout e durante o rollback.

**Timebox:** uma sessão de trabalho.

**Decision Deadline:** antes de congelar o plano RED→GREEN da Fase 7.

## Research Question(s)

**Primary Question:** o fluxo `mkdir child` → mover PID em `cgroup.procs` →
`cgroup.kill` → esperar `cgroup.events: populated 0` funciona sem `sudo` no
ambiente CachyOS de desenvolvimento?

**Secondary Questions:**

- Um descendente que executa `setsid()` permanece no cgroup?
- `cgroup.kill` encerra o descendente em nova sessão?
- O cgroup vazio pode ser removido de forma confiável?
- O fallback `seccomp` + PGID continua necessário quando o cgroup não está
  delegável?

## Investigation Plan

### Research Tasks

- [x] Identificar o mountpoint e a subárvore cgroup do processo.
- [x] Criar um cgroup filho com nome aleatório.
- [x] Mover um processo helper antes de ele criar o descendente `setsid`.
- [x] Confirmar a membership do descendente em `cgroup.procs`.
- [x] Executar `cgroup.kill` e observar `populated 0`.
- [x] Remover o cgroup e documentar as limitações.

### Success Criteria

- [x] O descendente `setsid` é encerrado por `cgroup.kill`.
- [x] `populated 0` é alcançado antes da remoção.
- [x] Nenhum processo de teste permanece vivo.
- [x] A recomendação de implementação e o fallback ficam documentados.

## Technical Context

**Related Components:** `cachyos-boot-rescue/src/backup.rs`, executor de comandos
transacionais.

**Dependencies:** Linux cgroup v2, kernel com `cgroup.kill`, diretório cgroup
delegável e gravável pelo usuário.

**Constraints:** o produto não deve elevar privilégios; o spike deve ser
reversível; nenhum disco, ESP, `/boot`, `/etc` ou NVRAM pode ser tocado.

## Research Findings

### Investigation Results

O host usa cgroup v2 unificado, kernel 6.18.60 e uma subárvore da aplicação
gravável pelo usuário. A subárvore corrente continha `cgroup.kill`,
`cgroup.freeze` e `cgroup.events`.

O protótipo criou um diretório cgroup filho diretamente abaixo do cgroup atual
da aplicação. O PID do helper foi movido por `cgroup.procs` antes de o helper
criar seu descendente. O descendente chamou `setsid()` e ficou em outra sessão,
mas permaneceu no mesmo cgroup por herança.

Após `cgroup.kill = 1`, `cgroup.events` alcançou `populated 0`, o PID do
descendente deixou de existir e `rmdir` do cgroup vazio foi aceito. Nenhum
processo ou diretório cgroup de teste permaneceu.

A primeira execução do protótipo falhou apenas porque a asserção comparou
`int` com `str`; a saída já mostrava os dois PIDs presentes. A correção foi
restrita ao script descartável do spike, que foi repetido com sucesso.

### Prototype/Testing Notes

Comando de prova executado em 20/11/2026:

```text
PASS moved_command_pid=153526 escaped_setsid_pid=153527
PASS cgroup.kill reached populated=0 and rmdir succeeded
```

O helper e seus arquivos viveram somente em `tempfile` sob `/tmp/opencode`. O
cgroup temporário foi removido no bloco `finally`, inclusive em caso de erro.

### External Resources

- [Kernel cgroup v2 documentation](https://docs.kernel.org/admin-guide/cgroup-v2.html)
- [`kill(2)`](https://man7.org/linux/man-pages/man2/kill.2.html)
- [`setsid(2)`](https://man7.org/linux/man-pages/man2/setsid.2.html)

## Decision

### Recommendation

Usar cgroup v2 como contenção primária quando uma subárvore delegável e
`cgroup.kill` estiverem disponíveis. Criar um cgroup exclusivo por comando,
mover o PID antes do `exec`, limpar o cgroup em todos os caminhos de retorno e
aguardar `populated 0` antes de capturar estado ou iniciar rollback.

Quando o cgroup não estiver disponível, usar o fallback aprovado: filtro
seccomp herdado que rejeita `setsid` e `setpgid`, processo em PGID próprio e
encerramento repetido até o grupo ficar vazio. Se nem o cgroup nem o fallback
seccomp puderem ser instalados, o comando não deve ser executado.

### Rationale

O cgroup sobrevive a `setsid`, `setpgid` e forks concorrentes, e `cgroup.kill`
oferece um critério verificável de quiescência. O fallback preserva uso em
ambientes sem delegação e fecha o escape exato observado, mas não deve ser
descrito como a mesma fronteira robusta do cgroup.

### Implementation Notes

- Descobrir o mountpoint cgroup v2 por `/proc/self/mountinfo`, sem presumir
  `/sys/fs/cgroup`.
- Descobrir o diretório corrente por `0::` em `/proc/self/cgroup`.
- Criar o cgroup filho com `mkdirat` e identificador aleatório.
- Mover o filho para o cgroup em `pre_exec`, antes de qualquer `fork` do comando
  e antes do `exec`.
- Em timeout, erro ou término do processo direto, executar `cgroup.kill`,
  aguardar `populated 0` e só então remover o cgroup.
- Aplicar a mesma contenção aos comandos de rollback.
- Não usar o cgroup para confinamento de filesystem; `authorized_roots` e a
  revisão explícita continuam sendo fronteiras distintas.

### Follow-up Actions

- [ ] Registrar a decisão preliminar no design canônico da Fase 7.
- [ ] Criar tarefas executáveis RED→GREEN.
- [ ] Atualizar o contrato de contenção e os documentos de segurança.

## Status History

| Date   | Status         | Notes                      |
| ------ | -------------- | -------------------------- |
| 2026-11-20 | 🟡 In Progress | Spike criado e delimitado |
| 2026-11-20 | 🟢 Complete | cgroup não privilegiado matou descendente `setsid`; fallback definido |

---

_Last updated: 2026-11-20 by OpenCode_
