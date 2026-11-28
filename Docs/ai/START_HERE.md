# Início para agentes

1. Leia [`../../AGENTS.md`](../../AGENTS.md) e [`CURRENT_STATUS.md`](CURRENT_STATUS.md).
2. Confira o diff existente e confirme o escopo/fase antes de alterar código.
3. Use [`DOCUMENTATION_MAP.md`](DOCUMENTATION_MAP.md) para abrir somente os contratos relacionados.

CachyOS Boot Rescue é uma aplicação Rust de diagnóstico e recuperação de boot. Prioriza CachyOS/Arch e a preservação de dados; não presume firmware, layout de disco, ESP ou bootloader.

**Estado:** Fases 1–7 concluídas; Fase 8 concluída com ressalvas explícitas. A fonte de verdade e as limitações estão em [`CURRENT_STATUS.md`](CURRENT_STATUS.md).

**Comandos:** na pasta `cachyos-boot-rescue/`, execute `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets` e `cargo build --locked`, conforme o escopo.

Não leia todo o diretório `Docs/` por padrão. Consulte os documentos por tarefa no mapa e valide qualquer afirmação contra código/testes atuais.
