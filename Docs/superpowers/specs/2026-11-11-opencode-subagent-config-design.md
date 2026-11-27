# OpenCode — Configuração de subagentes

**Data:** 11/11/2026
**Escopo:** configuração do harness OpenCode (V2.2.7), não código do produto Boot-rescue.

**Estado:** implementado em 11/11/2026. A configuração combinada, os cinco agentes e os dois plugins foram confirmados via `opencode debug config`, `opencode debug agents`, API e `opencode plugin list`. A disponibilidade dos três modelos e as regras de tracking também foram verificadas. Não foi feita uma chamada de modelo para testar delegação aninhada ao vivo.

## 1. Intenção

Habilitar subagentes no OpenCode de forma que produza o melhor resultado possível: o agente pai deve poder delegar pesquisa, análise e verificação a agentes especializados, com contexto fresco, permissões mínimas e modelos adequados à tarefa.

Baseline verificado antes da implementação (via `opencode api get /api/agent` e leitura dos arquivos de configuração):

| Item | Estado atual | Consequência |
|---|---|---|
| Tool `subagent` | existe; só `general` e `explore` (built-in) | nenhum agente especializado por domínio |
| `experimental.todo` | ausente (default `false`) | agentes não recebem `todowrite`; checklists viram texto solto |
| `experimental.subagent_depth` | ausente (default `1`) | subagente não pode delegar (build → general → general é impossível) |
| `general` → `subagent` | `deny` (policy shipped) | o único generalista não delega |
| `explore` → `subagent` | `deny` (policy shipped) | permanece folha read-only (desejado) |
| Permissão `subagent` no pai | herdada de `*: allow` | funciona, mas implícito |
| `.opencode/opencode.json` do projeto | chave V1 `plugin` (deprecated em V2) | funciona, mas fora da forma nativa |
| Modelos dos subagentes | herdados da sessão pai | comportamento muda junto com o modelo do pai |

## 2. Objetivos

- Permitir delegação em dois níveis: pai → generalista → explorador.
- Dar ao modelo pai um catálogo de agentes com `description` precisa (é ela que o modelo lê para escolher).
- Manter o princípio do projeto de separar diagnóstico de execução e leitura de escrita.
- Preservar todas as configurações existentes (global e do projeto).

## 3. Não-objetivos

- Não alterar o crate Rust, a fase 7 em andamento nem o estado do produto.
- Não criar agentes que escrevam no disco do usuário além do escopo explícito de cada um.
- Não sobrescrever as alterações locais pendentes em `CURRENT_STATUS.md` e `cachyos-boot-rescue/src/`.

## 4. Restrições

- OpenCode V2.2.7; fonte de verdade = `https://opencode.ai/docs/{agents,config,permissions,migrate-v1}`.
- `experimental.subagent_depth` é experimental e pode mudar; fica isolado em um único arquivo.
- Regra de precedência: a última regra que casa vence; regras de agente vêm depois das globais.
- `general` e `explore` têm policies shipped que negam `subagent`; precisam de override explícito por agente.
- Modelos disponíveis são os de `nvidia/*` (custo zero) e `opencode/*-free`.

## 5. Abordagens consideradas

| Abordança | Prós | Contras | Decisão |
|---|---|---|---|
| Só permissões, sem config nova | diff mínimo | não cria especialização; `todo` e profundidade continuam desligados | rejeitada |
| Só no projeto (`.opencode/`) | isolado no repo | não ajuda outros projetos; perde o ganho de `todo`/depth | rejeitada |
| **Global (base) + especialistas do projeto** | base reutilizável em qualquer repo; especialistas por domínio neste projeto; um único lugar por escopo | dois arquivos para manter | **escolhida** |

Escolhida por coerência com o modelo de precedência do OpenCode: configuração global para o que é genérico (`todo`, profundidade, overrides de built-in), configuração do projeto para o que é específico do domínio Boot-rescue.

## 6. Desenho

### 6.1 Global — `~/.config/opencode/opencode.json`

```
experimental.todo            = true          → tool todowrite para checklists
experimental.subagent_depth  = 2              → permite pai → general → explore
agents.general               → model fixo + allow apenas para agentes conhecidos
agents.explore               → model fixo (rápido, leitura)
```

- `general` recebe permissões `allow` para `explore`, `boot-diagnostician`, `safety-reviewer` e `test-runner`. Essas regras vêm depois da policy shipped `subagent|* deny`; agentes desconhecidos continuam negados.
- `explore` permanece folha (read-only), sem override de `subagent`.
- Modelos fixados por tarefa, para que o comportamento não mude junto com o modelo do pai:
  - `general` → `nvidia/deepseek-ai/deepseek-v4.1-flash` (raciocínio multi-etapa);
  - `explore` → `nvidia/openai/gpt-oss-20b` (rápido, orientado a código).
- `skills: ["~/.copilot/skills"]` e `$schema` são preservados.

### 6.2 Projeto — `.opencode/opencode.json`

- Chave `plugin` → `plugins` (forma nativa V2). Conteúdo idêntico.
- `$schema` adicionado para validação no editor.

### 6.3 Especialistas — `.opencode/agents/*.md`

Formato Markdown (frontmatter = campos de agente; corpo = system prompt), conforme docs V2.

| Agente | Papel | Permissões | Modelo |
|---|---|---|---|
| `boot-diagnostician` | Analisa o domínio de boot (GRUB, systemd-boot, Limine, ESP, kernels/initramfs, fstab) no crate e em `Docs/`; interpreta evidências de `lsblk`/`blkid`/`findmnt`/`efibootmgr` | `edit` deny; shell negado por padrão, com allowlist de comandos somente leitura | `nvidia/deepseek-ai/deepseek-v4.1-flash` |
| `safety-reviewer` | Revisa diffs contra as regras do `AGENTS.md` (integridade de dados, confirmação humana, backup antes de mutação, chroot confinado) | `edit` deny; `shell` só para `git diff/status/log/show` | `nvidia/stepfun-ai/step-5-preview` |
| `test-runner` | Executa a verificação do crate (`cargo fmt --check`, `clippy -D warnings`, `test --all-targets`, `build --locked`) e reporta | `edit` deny; shell negado por padrão, com allowlist dos comandos de validação | `nvidia/openai/gpt-oss-20b` |

Todos com `mode: subagent`, `steps` limitado e `description` em formato de gatilho ("use quando…"), porque a descrição é o sinal que o modelo pai usa para escolher o agente.

O `boot-diagnostician` nega shell por padrão e libera apenas comandos de leitura usados para coletar evidências. Isso evita depender de uma lista incompleta de comandos destrutivos.

### 6.4 Documentação

- `Docs/ai/DOCUMENTATION_MAP.md` aponta para os agentes e este desenho.
- `.gitignore` permite versionar `.opencode/opencode.json` e `.opencode/agents/*.md`, mantendo o restante do estado local ignorado.
- `CURRENT_STATUS.md` não foi alterado: a configuração de ferramentas não muda a fase do produto.

## 7. Verificação

1. `opencode debug config` → `experimental.todo`, `subagent_depth: 2`, modelos e `plugins` presentes.
2. `opencode debug agents` e `opencode api get /api/agent?...` → três especialistas descobertos; `general` tem allowlists nominais; `explore` continua folha.
3. `opencode plugin list` → superpowers e graphify carregados.
4. `opencode models` → os três modelos configurados estão disponíveis.
5. `git check-ignore` → arquivos `.opencode/agents/*.md` não são ignorados.
6. Os JSONs global e de projeto parseiam corretamente.
7. Uma chamada real para testar delegação aninhada não foi executada; a validação cobre configuração/permissões, não a resposta do provedor.

## 8. Decisões do implementador (não do usuário)

- Modelos fixados por agente em vez de herança da sessão (estabilidade de comportamento).
- `question` continua negado em `general` (subagente não interrompe o usuário; o pai intermedeia).
- `explore` não recebe permissão de `subagent` (mantido como folha read-only).
- Especialistas vivem no repo (são do domínio Boot-rescue); a base genérica vive no global.

## 9. Fora do escopo

- Adicionar `~/.config/opencode/AGENTS.md` global (o `AGENTS.md` do repo já cobre as regras).
- Migrar o diretório `~/.config/opencode/skill/` (singular) para `skills/` — hoje as skills são descobertas por `~/.agents/skills/` e `~/.copilot/skills`; mexer nisso é uma tarefa separada.
- Habilitar `experimental.background_compaction` e `experimental.image_generate`.
