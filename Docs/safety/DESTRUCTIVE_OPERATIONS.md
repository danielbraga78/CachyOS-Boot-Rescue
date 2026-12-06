# Operações destrutivas da Fase 7 e Reparo Automático

## Princípio

Nenhum comando mutável de um `RepairPlan` é executado sem backup verificado e
confirmação humana explícita vinculada ao plano revisado. A Fase 7 implementa
somente esse mecanismo genérico; não executa reparadores de GRUB, Limine,
initramfs ou NVRAM.

### Reparo Automático (novo escopo)

O fluxo de reparo automático iniciado no diagnóstico (`r` → wizard → `y`)
adiciona uma camada de autorização **antes** da criação do plano de reparo:

1. **Wizard de escolhas** (`RepairSetupScreen`): apresenta raiz, ESP, mountpoint ESP, bootloader detectados
2. **Confirmação explícita** (`y`): cria `RepairAuthorization` de uso único vinculada ao `RepairTarget`
3. **Orquestração automática**: monta alvo, prepara chroot, executa diagnóstico, seleciona reparador, executa reparo com backup/validação/rollback
4. **Autorização consumida**: `RepairAuthorization` não persiste entre operações

Não há "sim para tudo" nem autorização genérica persistente.

## Autorização por plano

A autorização pertence a uma transação e a um plano específico:

1. `run_preflight` valida a estrutura e as pré-condições;
2. `create_backup` cria e verifica o backup;
3. `request_confirmation` apresenta o plano e registra
   `ConfirmationRequested`;
4. `record_confirmation` recebe o fingerprint do plano exibido e a decisão da
   pessoa;
5. `apply_step` recalcula o fingerprint e recusa se o plano tiver mudado.

Abrir o diálogo não equivale a confirmar. Somente `record_confirmation(...,
true)` autoriza a execução, e somente `ConfirmationGiven` é registrado como
confirmação concedida.

Não existe “sim para tudo”, confirmação de sessão ou autorização automática de
operações futuras.

## Fingerprint e alterações do plano

O fingerprint é recalculado a partir do `RepairPlan` em memória. A confirmação é
aceita somente quando ele coincide com o fingerprint apresentado na revisão.

A autorização não é persistida como um “sim permanente”. Depois de uma
interrupção, `resume` exige nova confirmação nos estados que ainda permitem
aplicação.

O fingerprint de confirmação é um mecanismo interno de vínculo dentro do
processo. O checksum estável `fnv1a64:` protege o conteúdo do backup e é um
formato diferente; ele não deve ser descrito como prova criptográfica de
autenticidade do plano.

## Ordem obrigatória

A ordem segura é:

```text
validar plano
  -> verificar pré-condições
  -> criar backup verificado
  -> solicitar confirmação
  -> registrar confirmação do fingerprint
  -> verificar integridade do backup da etapa
  -> executar comandos
  -> capturar estado observado
  -> executar validação posterior
  -> permitir próxima etapa ou commit
```

Uma etapa mutável deve declarar `validation: Some(StepValidation)`. O preflight
recusa uma etapa com comandos e sem validação posterior.

## Raízes autorizadas

`RepairPlan.authorized_roots` delimita os caminhos que o mecanismo gerencia:

- todo `affected_path` deve estar sob pelo menos uma raiz autorizada;
- todo `restore_path` de rollback deve estar coberto pelos caminhos afetados da
  mesma etapa;
- caminhos absolutos com componente `..` são recusados;
- o ancestral existente mais próximo é canonicalizado, de modo que um symlink no
  diretório pai que escape da raiz seja recusado;
- caminhos sobrepostos são recusados porque tornariam a restauração ambígua.

Essas regras confinam os arquivos descritos pelo plano. Elas não limitam o que
um programa arbitrário faz depois de iniciado.

## Comandos visíveis

Cada comando é representado como executável e argumentos separados. A API não
interpreta shell, não concatena entrada em uma linha de shell e não executa
comandos por meio de `sh -c`.

A revisão do plano deve mostrar:

- executável;
- argumentos;
- caminhos afetados;
- risco;
- pré-condições;
- validação posterior;
- instruções de rollback.

Comandos externos têm timeout e captura de stdout/stderr limitada. No timeout,
o grupo de processos é encerrado para impedir que descendentes continuem
escrevendo ou mantenham pipes abertos. Argumentos não são registrados em log e
stderr é sanitizado antes de compor erros ou o journal. Isso reduz riscos de
bloqueio, consumo de recursos e exposição de segredos, mas não transforma o
executável em uma operação segura por definição.

## Limite de confinamento dos argumentos

A API não consegue provar estaticamente que um binário arbitrário respeita
`authorized_roots`. Um comando pode escrever fora dos caminhos declarados,
interpretar suas próprias opções ou invocar outros processos.

Por isso:

- os comandos e argumentos precisam ser visíveis e compreensíveis na revisão;
- argumentos não confiáveis não devem ser interpolados em shell;
- o plano deve declarar apenas o que realmente pretende alterar;
- a instalação selecionada e o contexto de execução devem ser explícitos;
- a revisão humana é a salvaguarda final para essa limitação.

## Confinamento do backup

As cópias ficam sob caminhos relativos dentro da raiz privada da transação.
Componentes `..` e caminhos absolutos são recusados. A raiz de backup é criada
ou exigida com permissões `0700`, e os arquivos de transação usam `0600`.

## Limites da Fase 7

- A Fase 7 não conecta comandos reais de reparação.
- Não há suporte a backup remoto.
- Não há expurgo automático de backups.
- Não há modo de força para sobrescrever divergência detectada.
- Um processo com privilégios suficientes pode escrever fora da raiz autorizada;
  o módulo não eleva privilégios implicitamente.
