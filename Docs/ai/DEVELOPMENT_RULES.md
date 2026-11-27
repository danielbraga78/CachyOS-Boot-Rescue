# Regras de desenvolvimento Rust

- Confirme `edition`, `rust-version`, dependências e APIs no `Cargo.toml` e no código atual.
- Preserve separação entre diagnóstico e operações mutáveis; represente estados desconhecidos como desconhecidos.
- Use processos com binário e argumentos separados. Propague erros com contexto; não silencie falhas.
- Documente APIs públicas e adicione testes focados para novos comportamentos e falhas.
- Use fixtures, mocks ou diretórios temporários para armazenamento; nunca execute testes em discos reais.
- Adicione dependências somente quando necessárias e mantenha `Cargo.lock` coerente.
- A documentação do produto fica em `Docs/`; uma fonte canônica por assunto.
- Atualize o status apenas quando o estado verificado de fase mudar. Não declare hardware real validado com base em testes simulados.

Execute na pasta `cachyos-boot-rescue/`:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --locked
```

Reexecute os comandos pertinentes à alteração; reporte falhas sem ocultá-las.
