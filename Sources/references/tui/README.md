# Referências de interface de terminal (TUI)

Este diretório reúne projetos de referência para o estudo de TUIs (Text
User Interfaces). Nenhum deles é código-fonte do CachyOS Boot Rescue nem
constitui dependência do crate principal.

## Projeto clonado

| Projeto | Referência | Escopo nesta referência |
|---------|------------|-------------------------|
| [yazi](https://github.com/sxyazi/yazi) | Checkout local não versionado | Gerenciador de arquivos para terminal escrito em Rust, construído com `ratatui` + `crossterm`. Usado apenas como referência de implementação de TUI (layout adaptativo, tema, widgets e loop de eventos). |

## Restrição de uso

Este material é **somente referência para o desenvolvimento da TUI** do CachyOS
Boot Rescue. O domínio de aplicação do yazi (gerenciador de arquivos) é
diferente do domínio do projeto (diagnóstico e recuperação de boot Linux).
Não copie comportamento de boot, partição, EFI, chroot ou operações de
armazenamento do yazi para o crate principal.

O checkout do yazi usado para consulta é local e não faz parte deste
repositório.

Consulte [`AGENTS.md`](../../../../AGENTS.md) e [`Docs/ai/CURRENT_STATUS.md`](../../../../Docs/ai/CURRENT_STATUS.md)
antes de iniciar qualquer tarefa de implementação.
