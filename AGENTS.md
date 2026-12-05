# Instruções para agentes

No início de cada sessão, leia obrigatoriamente `Docs/ai/PROJECT_PREFERENCES.md` e `Docs/ai/CURRENT_STATUS.md`, além de `Docs/ai/START_HERE.md`.
Use `Docs/ai/DOCUMENTATION_MAP.md` para abrir apenas o contexto relevante à tarefa.

## Preferências e encaminhamentos do usuário

- Sempre que o usuário expressar uma preferência, uma direção, um encaminhamento ou uma decisão sobre como trabalhar no projeto, adicione o item a `Docs/ai/PROJECT_PREFERENCES.md` assim que ele for identificado.
- Preserve a intenção original em palavras claras, sem substituir preferências por inferências. Evite duplicar itens já registrados; quando algo já registrado mudar, atualize o item anterior em vez de criar um novo registro contraditório.
- Use o arquivo como fonte obrigatória de preferências persistentes. Quando o usuário pedir algo que contradiga o arquivo, aplique a instrução mais recente e atualize o registro.
- Não adicione a preferências fatos de estado temporários, resultados de validação ou progresso de implementação; esses dados pertencem a `Docs/ai/CURRENT_STATUS.md`.

## Segurança e integridade

- Diagnostique antes de reparar. Nunca presuma distribuição/versão, firmware, tabela de partições, bootloader, filesystem ou ponto de montagem.
- Antes de qualquer reparo, identifique o sistema-alvo e valide a raiz, a ESP e as montagens reais. Não presuma `/boot/efi`; a ESP pode estar em `/efi`, `/boot` ou outro local.
- Operações de leitura são o padrão. Formatar, particionar, alterar boot/EFI/NVRAM, remover kernels ou escrever diretamente em dispositivos exige autorização explícita do usuário.
- Antes de alterar arquivos críticos, preserve uma cópia com permissões relevantes, informe o caminho e valide o resultado.
- Prepare um Chroot somente após identificar a raiz e as montagens necessárias (`/dev`, `/proc`, `/sys`, `/run`).
- Use argumentos de processo separados; não passe dados externos por uma shell. Evite `sudo` sem necessidade e nunca o use para ocultar erros.
- Exponha códigos de saída e erros; não registre senhas, chaves, tokens ou outros dados sensíveis.
- Testes de armazenamento usam fixtures, mocks ou diretórios temporários. Nunca use discos reais.

## Fluxo do repositório

- Inspecione o diff e preserve alterações locais não relacionadas.
- Trabalhe no escopo solicitado; confirme o código e os testes antes de declarar algo concluído.
- `Docs/ai/CURRENT_STATUS.md` é a fonte única do status. A documentação do projeto fica em `Docs/`; atualize o status apenas quando evidências de fase mudarem.
- O escopo inicial das 10 fases foi encerrado; o foco atual é debug e refinamento. Use `Docs/ai/CURRENT_STATUS.md` como fonte de status e não reabra o roadmap concluído.
- Não crie cópias de contexto ou planos concluídos. Mantenha uma fonte canônica por assunto.
- Não faça commits, publicação de pacotes ou releases sem solicitação.
- Nenhuma skill, pasta de fornecedores de IA (ex.: `.opencode/`), `.agents/skills`, `skills-lock.json`, `.mcp/`, `.cursor/`, `.windsurf/` ou qualquer outra coisa que possa afetar o comportamento de agentes de IA deve ser adicionada ao repositório nem ao `git ignore` de forma a afetar outros clones. Sempre que instalarem skills, plugins ou MCPs locais para este projeto, adicionem-nos ao `.gitignore` para que agentes de IA em outro PC não sejam afetados pelas configurações pessoais instaladas neste clone.

## Verificação Rust

Execute na raiz de `cachyos-boot-rescue/`, escolhendo as verificações pertinentes:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --locked
```

## Done means

- Na raiz do crate, `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets` e `cargo build --locked` passam.
- Toda mudança de comportamento tem um teste focado que falha sem a correção; testes de armazenamento usam somente fixtures, mocks ou diretórios temporários.
- O job `msrv` da CI passa `cargo build --locked` e `cargo test --all-targets` com Rust 1.99.0.
- Após concluir qualquer tarefa, sempre atualize a documentação do app em `Docs/`.
- Ao finalizar qualquer correção ou implementação, sempre atualize o relatório de estado do projeto em `Docs/reports/estado_projeto.html` com o novo estado do código, testes e validações.

## Never merges without a human

Uma pessoa precisa ter lido o diff antes de ele ser integrado. Uma aprovação genérica do objetivo não substitui a revisão deste diff.

- Alterações em `cachyos-boot-rescue/src/storage/` ou `cachyos-boot-rescue/src/chroot/`.
- Alterações em `cachyos-boot-rescue/src/backup.rs`.
- Código que escreve em dispositivos, tabelas de partição, EFI/NVRAM ou configuração de boot.

## Grafo do projeto

Se `graphify-out/graph.json` existir, use `graphify query` para perguntas sobre o código. Após mudanças no código, execute `graphify update .`. Sempre use graphify para agilizar a busca de arquivos no projeto antes de percorrer diretórios manualmente.

## Seleção de skills

Antes de executar qualquer tarefa, analise a tarefa proposta e, dependendo dela, considere usar uma skill em `.agents/skills` para executá-la. Quando uma skill aplicável existir, invocá-la é obrigatório — não execute a tarefa manualmente se uma skill puder fazê-lo.
