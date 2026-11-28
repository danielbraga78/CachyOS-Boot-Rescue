# CachyOS Boot Rescue

[![CI](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.99%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Stage](https://img.shields.io/badge/stage-experimental-yellow)](Docs/ai/CURRENT_STATUS.md)

**A read-first Linux boot diagnosis and recovery tool, built with CachyOS and Arch Linux in mind.**

It brings system discovery, boot diagnostics, a terminal interface, and carefully reviewed recovery plans together. The project is experimental: automated tests use fixtures and temporary directories, but boot repair has not been validated in disposable UEFI virtual machines or on real hardware.

[Português (Brasil)](README.pt-BR.md) · [Current status](Docs/ai/CURRENT_STATUS.md) · [Compatibility matrix](Docs/testing/HARDWARE_MATRIX.md) · [Roadmap](Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md)

## What it does

- Discovers Linux installations, disks, filesystems, and candidate EFI System Partitions (ESPs).
- Reports boot-related evidence for GRUB, Limine, kernels, initramfs, and EFI entries.
- Provides a terminal UI for discovery, diagnostics, mount review, logs, and reports.
- Builds explicit repair plans for supported GRUB, Limine, and `mkinitcpio` operations.
- Uses preflight checks, backups, confirmation, transaction journaling, and rollback mechanisms for planned changes.

The tool does **not** promise that a detected setup is repairable or that a repair will boot. An operator must review the target and every proposed plan; never treat automated output as proof of hardware compatibility.

## Project status

The project is under active development. Phases 1–9 are recorded as complete,
and Phase 10 packaging is in progress. This test package is intended for
disposable VM validation; it is not a stable release. That milestone does not
mean every boot layout or repair has been validated:

- GRUB/Limine repair execution and actual boot have **not** been tested in a disposable UEFI VM or on physical hardware.
- Filesystem-image tests requiring loop devices and privileged mounts have **not** been run.
- Some repair-plan combinations remain limited; see the [current status](Docs/ai/CURRENT_STATUS.md) and [compatibility matrix](Docs/testing/HARDWARE_MATRIX.md).
- Do not use this project as the only recovery path for important systems.

## Build and inspect

Requirements: Rust and Cargo **1.99 or newer**.

```bash
git clone https://github.com/danielbraga78/CachyOS-Boot-Rescue.git
cd CachyOS-Boot-Rescue/cachyos-boot-rescue
cargo build --locked
cargo run --locked -- --help
```

Run the test suite from the crate directory:

```bash
cargo test --all-targets
```

Further development checks are listed in [`AGENTS.md`](AGENTS.md).

## Installation via Arch package

The test candidate is distributed as an Arch Linux package (`.pkg.tar.zst`),
installable with `pacman -U`. It is a pre-release for disposable VM testing,
not a stable release. Installing or removing the package does not modify
disks, EFI, NVRAM, or perform boot repairs.

Download the package and verify its checksums from the
[v0.1.0-test.2 GitHub pre-release](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.2).

```bash
# Install
sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst

# Upgrade
sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst

# Remove
sudo pacman -R cachyos-boot-rescue

# Verify the binary works
cachyos-boot-rescue --version
```

Dependencies:

- Required: `gcc-libs` (part of the base Arch/CachyOS system).
- Optional (detected at runtime): `grub`, `limine`, `mkinitcpio`,
  `efibootmgr`.

See [`Docs/development/PACKAGING.md`](Docs/development/PACKAGING.md) and
[`Docs/development/RELEASES.md`](Docs/development/RELEASES.md) for packaging
details, and [`Docs/README.md`](Docs/README.md) for the documentation index.


## Safety first

This software interacts with storage and boot configuration, so use it cautiously:

- Discovery and diagnostics are intended to be read-only; repairs and mount/chroot actions can change the target system.
- Confirm the target installation, root filesystem, ESP, and actual mountpoints yourself. The ESP may be mounted at `/efi`, `/boot`, `/boot/efi`, or elsewhere.
- Review every proposed command and affected path. Do not approve a plan you do not understand.
- Automated tests use synthetic fixtures and temporary directories, never physical disks.
- Back up important data independently before attempting recovery.

See the [privilege model](Docs/architecture/PRIVILEGE_MODEL.md), [destructive-operation policy](Docs/safety/DESTRUCTIVE_OPERATIONS.md), and [test strategy](Docs/testing/TEST_STRATEGY.md).

## Documentation

| Start here | |
|---|---|
| Project status and known limitations | [`Docs/ai/CURRENT_STATUS.md`](Docs/ai/CURRENT_STATUS.md) |
| Tested and untested configurations | [`Docs/testing/HARDWARE_MATRIX.md`](Docs/testing/HARDWARE_MATRIX.md) |
| How testing is organized | [`Docs/testing/TEST_STRATEGY.md`](Docs/testing/TEST_STRATEGY.md) |
| User and developer documentation index | [`Docs/README.md`](Docs/README.md) |
| Roadmap and phase acceptance criteria | [`Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md`](Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md) |

## Contributing

Human contributions are welcome. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening an issue or pull request. Please use synthetic fixtures or disposable virtual machines for tests; never use real disks or a production boot setup as a test environment.

Have a question or idea? Start a [Discussion](https://github.com/danielbraga78/CachyOS-Boot-Rescue/discussions). Report reproducible defects through [Issues](https://github.com/danielbraga78/CachyOS-Boot-Rescue/issues).

---

# CachyOS Boot Rescue (Português)

**Ferramenta de diagnóstico e recuperação de inicialização Linux, com foco inicial em CachyOS e Arch Linux.**

O projeto reúne descoberta do sistema, evidências de boot, interface de terminal e planos de recuperação revisáveis. Está em estágio **experimental**: os testes automatizados usam fixtures e diretórios temporários, mas reparos de boot ainda não foram validados em VM UEFI descartável nem em hardware real.

[English version](#cachyos-boot-rescue) · [Status atual](Docs/ai/CURRENT_STATUS.md) · [Matriz de compatibilidade](Docs/testing/HARDWARE_MATRIX.md) · [Roadmap](Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md)

## O que oferece

- Descoberta de instalações Linux, discos, filesystems e possíveis partições EFI (ESP).
- Evidências de boot para GRUB, Limine, kernels, initramfs e entradas EFI.
- TUI para descoberta, diagnóstico, revisão de montagem, logs e relatórios.
- Planos explícitos para operações suportadas com GRUB, Limine e `mkinitcpio`.
- Verificações prévias, backups, confirmação, journal transacional e mecanismos de rollback.

O programa não garante que uma instalação possa ser reparada nem que uma operação vá inicializar corretamente. A pessoa operadora deve conferir o sistema-alvo e revisar cada plano; resultados automatizados não comprovam compatibilidade com hardware.

## Estado do projeto

As Fases 1–9 estão registradas como concluídas; empacotamento e releases ainda estão planejados. Isso não significa que todos os layouts e reparos foram validados:

- Execução de reparos GRUB/Limine e boot real **não foram testados** em VM UEFI descartável nem em hardware físico.
- Testes de imagens de filesystem com loop devices e mounts privilegiados **não foram executados**.
- Algumas combinações de planos de reparo ainda têm limitações; consulte o [status atual](Docs/ai/CURRENT_STATUS.md) e a [matriz de compatibilidade](Docs/testing/HARDWARE_MATRIX.md).
- Ainda não há pacote instalável ou release publicada. Não use o projeto como único recurso de recuperação de sistemas importantes.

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

Verificações adicionais de desenvolvimento estão em [`AGENTS.md`](AGENTS.md). Ainda não há pacote de instalação ou release estável.

## Segurança em primeiro lugar

Este software interage com armazenamento e configuração de boot:

- Descoberta e diagnóstico são projetados para leitura; reparos e operações de montagem/chroot podem alterar o sistema-alvo.
- Confirme a instalação, raiz, ESP e montagens reais. A ESP pode estar em `/efi`, `/boot`, `/boot/efi` ou outro local.
- Revise cada comando e caminho afetado. Não confirme um plano que não compreenda.
- Testes automatizados usam dados sintéticos e diretórios temporários, nunca discos físicos.
- Mantenha backups independentes antes de qualquer tentativa de recuperação.

Consulte o [modelo de privilégios](Docs/architecture/PRIVILEGE_MODEL.md), a [política de operações destrutivas](Docs/safety/DESTRUCTIVE_OPERATIONS.md) e a [estratégia de testes](Docs/testing/TEST_STRATEGY.md).

## Contribuições

Contribuições humanas são bem-vindas. Leia [`CONTRIBUTING.md`](CONTRIBUTING.md) antes de abrir uma issue ou pull request. Use fixtures sintéticas ou VMs descartáveis; nunca teste em discos reais ou em uma instalação de produção.

Dúvidas e ideias: [discussões](https://github.com/danielbraga78/CachyOS-Boot-Rescue/discussions). Problemas reproduzíveis: [issues](https://github.com/danielbraga78/CachyOS-Boot-Rescue/issues).
