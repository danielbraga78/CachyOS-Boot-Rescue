# CachyOS Boot Rescue

[![CI](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.99%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Estágio](https://img.shields.io/badge/estágio-experimental-yellow)](Docs/ai/CURRENT_STATUS.md)

**Ferramenta de diagnóstico e recuperação de inicialização Linux, com foco inicial em CachyOS e Arch Linux.**

O projeto reúne descoberta do sistema, evidências de boot, interface de terminal e planos de recuperação revisáveis. Está em estágio **experimental**: os testes automatizados usam fixtures e diretórios temporários, mas reparos de boot ainda não foram validados em VM UEFI descartável nem em hardware real.

[English](README.md) · [Status atual](Docs/ai/CURRENT_STATUS.md) · [Matriz de compatibilidade](Docs/testing/HARDWARE_MATRIX.md)

## O que oferece

- Descoberta de instalações Linux, discos, filesystems e possíveis partições EFI (ESP).
- Evidências de boot para GRUB, Limine, kernels, initramfs e entradas EFI.
- TUI para descoberta, diagnóstico, revisão de montagem, logs e relatórios.
- Planos explícitos para operações suportadas com GRUB, Limine e `mkinitcpio`.
- Verificações prévias, backups, confirmação, journal transacional e mecanismos de rollback.

O programa não garante que uma instalação possa ser reparada nem que uma operação vá inicializar corretamente. A pessoa operadora deve conferir o sistema-alvo e revisar cada plano; resultados automatizados não comprovam compatibilidade com hardware.

## Estado do projeto

As dez fases do desenvolvimento inicial estão concluídas; o foco agora é
debug e refinamento. A versão mais recente é uma pré-release de teste, não
uma release estável. Isso não significa que todos os layouts e reparos foram validados:

- Execução de reparos GRUB/Limine e boot real **não foram testados** em VM UEFI descartável nem em hardware físico.
- Testes de imagens de filesystem com loop devices e mounts privilegiados **não foram executados**.
- Algumas combinações de planos de reparo ainda têm limitações; consulte o [status atual](Docs/ai/CURRENT_STATUS.md) e a [matriz de compatibilidade](Docs/testing/HARDWARE_MATRIX.md).
- A pré-release [`v0.1.0-test.9`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.9) inclui o pacote Arch `0.1.0-10`, sem mudanças funcionais em relação à `test.8`. Não use o projeto como único recurso de recuperação de sistemas importantes.

## Compilar e consultar

Requisitos: Rust e Cargo **1.99 ou superior**.

```bash
git clone https://github.com/danielbraga78/CachyOS-Boot-Rescue.git
cd CachyOS-Boot-Rescue/cachyos-boot-rescue
cargo build --locked
cargo run --locked -- --help
```

Para executar os testes, permaneça na raiz do crate:

```bash
cargo test --all-targets
```

Verificações adicionais de desenvolvimento estão em [`AGENTS.md`](AGENTS.md). O pacote atual é uma pré-release de teste; ainda não há release estável.

## Segurança em primeiro lugar

Este software interage com armazenamento e configuração de boot:

- Descoberta e diagnóstico são projetados para leitura; reparos e operações de montagem/chroot podem alterar o sistema-alvo.
- Confirme a instalação, raiz, ESP e montagens reais. A ESP pode estar em `/efi`, `/boot`, `/boot/efi` ou outro local.
- Revise cada comando e caminho afetado. Não confirme um plano que não compreenda.
- Testes automatizados usam dados sintéticos e diretórios temporários, nunca discos físicos.
- Mantenha backups independentes antes de qualquer tentativa de recuperação.

Consulte o [modelo de privilégios](Docs/architecture/PRIVILEGE_MODEL.md), a [política de operações destrutivas](Docs/safety/DESTRUCTIVE_OPERATIONS.md) e a [estratégia de testes](Docs/testing/TEST_STRATEGY.md).

## Documentação

- [Status atual e limitações conhecidas](Docs/ai/CURRENT_STATUS.md)
- [Matriz de hardware e compatibilidade](Docs/testing/HARDWARE_MATRIX.md)
- [Estratégia de testes](Docs/testing/TEST_STRATEGY.md)
- [Índice da documentação](Docs/README.md)
- [Debug, refinamento e testes](Docs/testing/TEST_STRATEGY.md)

## Contribuições

Contribuições são bem-vindas. Leia [`CONTRIBUTING.md`](CONTRIBUTING.md) antes de abrir uma issue ou pull request. Use fixtures sintéticas ou VMs descartáveis; nunca teste em discos reais ou em uma instalação de produção.

Dúvidas e ideias: [discussões](https://github.com/danielbraga78/CachyOS-Boot-Rescue/discussions). Problemas reproduzíveis: [issues](https://github.com/danielbraga78/CachyOS-Boot-Rescue/issues).
