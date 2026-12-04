# Início para agentes

1. Leia obrigatoriamente [`../../AGENTS.md`](../../AGENTS.md), [`PROJECT_PREFERENCES.md`](PROJECT_PREFERENCES.md) e [`CURRENT_STATUS.md`](CURRENT_STATUS.md).
2. Confira o diff existente e confirme o escopo/foco atual antes de alterar código.
3. Use [`DOCUMENTATION_MAP.md`](DOCUMENTATION_MAP.md) para abrir somente os contratos relacionados.
4. Registre toda preferência, direção ou encaminhamento novo do usuário em [`PROJECT_PREFERENCES.md`](PROJECT_PREFERENCES.md).

CachyOS Boot Rescue é uma aplicação Rust de diagnóstico e recuperação de boot. Prioriza CachyOS/Arch e a preservação de dados; não presume firmware, layout de disco, ESP ou bootloader.

**Estado:** escopo inicial das 10 fases encerrado; foco atual em debug e refinamento. O status, as limitações e as validações pendentes estão em [`CURRENT_STATUS.md`](CURRENT_STATUS.md).

**Comandos:** na pasta `cachyos-boot-rescue/`, execute `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets` e `cargo build --locked`, conforme o escopo.

Não leia todo o diretório `Docs/` por padrão. Consulte os documentos por tarefa no mapa e valide qualquer afirmação contra código/testes atuais.
