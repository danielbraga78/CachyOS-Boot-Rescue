# Modelo de Ameaca - Fase 9

## Escopo

Este modelo cobre a infraestrutura de testes da Fase 9 e os limites de seguranca
dos reparos de boot. Os testes nao acessam discos reais, ESP, `/boot`, `/efi`,
`/etc`, NVRAM ou hardware fisico; todos usam fixtures, mocks ou diretorios
temporarios.

## Ativos

- Raiz e arquivos da instalacao Linux selecionada.
- ESP e artefatos EFI, incluindo entradas compartilhadas de Windows.
- Backups, manifestos, journals e estado persistido de transacoes.
- Credenciais, chaves LUKS, tokens e identificadores sanitizados.
- Integridade do plano e da confirmacao humana.

## Ameacas e controles

| Ameaca | Impacto | Controle implementado | Evidencia |
|---|---|---|---|
| Execucao sem backup ou confirmacao | Modificacao nao autorizada | Preflight, backup, fingerprint e confirmacao obrigatorios | Testes de transacao |
| Modificacao fora das raizes autorizadas | Alteracao de sistema nao selecionado | Validacao canonica de scope e rejeicao de symlink traversal | Testes de seguranca |
| Restauracao concorrente divergente | Sobrescrever arquivo externo alterado | Revalidacao antes da restauracao e report de failed_paths | Testes de rollback |
| Caminhos pai/filho ambiguos | Restauraçao incompleta ou diretório órfão | Validacao hierarquica e rollback filho-antes-pai | Testes unitarios de backup |
| Segredo em logs ou journal | Vazamento de credenciais | Sanitizacao de senha, token, chave SSH, key-file, MAC, UUID e URL | Testes de logging e seguranca |
| Timeout sem limpeza | Processo filho continua ou monta recursos ociosos | Encerramento do grupo de processos e timeout controlado | Testes de injeção de falhas |
| Estado persistido truncado/corrompido | Retomada ambigua ou repeticao de comando parcial | Reconciliacao e estado seguro que impede reexecucao | Testes de recovery |
| Mudanca do plano apos revisao | Confirmacao vinculada ao plano errado | Recalculo e comparacao de fingerprint | Testes de transacao |
| Presenca de hardware real nos testes | Escrita ou boot acidental | Proibicao de hardware fisico e uso exclusivo de temporarios | `cargo test --all-targets` |

## Limites conhecidos

- O checksum FNV-1a nao autentica um atacante com acesso a backup e manifest.
- O confinamento nao limita um executavel arbitrario que receba autorizacao
  manual para agir fora das raizes declaradas.
- Testes temporarios nao demonstram compatibilidade em hardware, VM UEFI, loop
  devices ou boot real.
- Caminhos de key-file com aspas e espacos sao tratados pela sanitizacao;
  anonimizacao perfeita nao pode ser garantida por regex.

## Evidencia da Fase 9

O modelo foi validado por 464 testes em `cargo test --all-targets`, sem falhas,
alem de `cargo fmt --check`, `cargo clippy --all-targets --all-features
-- -D warnings`, `cargo build --locked` e verificacoes de auditoria registradas
nos documentos de status.
