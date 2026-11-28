# Catálogo de Fixtures de Teste

## Visão Geral

Fixtures são dados sintéticos baseados em saídas reais de ferramentas do sistema (`lsblk --json`, `blkid -o json`, `efibootmgr -v`, `/proc/mounts`, `/etc/fstab`, etc.). Eles permitem testes determinísticos, rápidos e isolados sem hardware real.

## Estrutura de Diretórios

```
tests/fixtures/
├── lsblk/                    # Fixtures de descoberta (Fase 3)
│   ├── sata.json
│   ├── nvme.json
│   ├── multiple-esps.json
│   ├── no-labels.json
│   ├── removable-disk.json
│   ├── incomplete-data.json
│   └── luks-encrypted.json
├── repair/                   # Fixtures de reparo (Fase 8+) — PLANEJADAS, não criadas neste checkpoint
│   ├── grub/
│   │   ├── efi-at-efi-boot-separate.json   # ESP em /efi, boot separado
│   │   ├── unified-boot-on-esp.json        # /boot = ESP (systemd-boot style)
│   │   ├── efi-at-boot-efi.json            # ESP em /boot/efi (Fedora/Ubuntu)
│   │   ├── multiple-esps-linux.json        # 2+ ESPs Linux
│   │   ├── btrfs-subvolumes.json           # Btrfs com @ @home
│   │   ├── luks-btrfs.json                 # LUKS + Btrfs
│   │   └── dual-boot-windows.json          # GRUB + Windows Boot Manager
│   ├── limine/
│   │   ├── efi-at-efi.json                 # Limine em /efi
│   │   ├── limine-config-variants.json     # Múltiplos limine.conf
│   │   └── btrfs-subvolumes.json
│   └── initramfs/
│       ├── mkinitcpio-presets-standard.json
│       ├── mkinitcpio-multiple-kernels.json
│       ├── mkinitcpio-with-fallback.json
│       └── dracut-detected.json            # Apenas detectado, sem plano executável
└── failure-injection/        # Fixtures para injeção de falhas
    ├── esp-no-space.json
    ├── missing-uuid.json
    ├── mountpoint-busy.json
    ├── efi-not-mounted.json
    ├── invalid-grub-config.json
    ├── invalid-limine-config.json
    ├── missing-grub-install.json
    ├── missing-mkinitcpio.json
    ├── command-timeout.json
    └── concurrent-modification.json
```

---

## Fixtures de Descoberta (`lsblk/`)

### `sata.json`
- 1 disco SATA (`sda`), 3 partições
- 1 ESP (sda1, FAT32, label "EFI", montada em `/boot/efi`)
- 1 root ext4 (sda2, montada em `/`)
- 1 swap (sda3)
- Layout: UEFI + ESP em `/boot/efi`

### `nvme.json`
- 1 NVMe (`nvme0n1`), 3 partições
- 1 ESP (nvme0n1p1, FAT32, label "EFI", montada em `/efi`)
- 1 root btrfs (nvme0n1p2, subvolumes `@`, `@home`)
- Layout: UEFI + ESP em `/efi` (padrão Arch/CachyOS)

### `multiple-esps.json`
- 2 discos (`sda`, `sdb`), 6 partições
- 3 ESPs: sda1 (Linux), sda2 (Windows), sdb1 (Linux backup)
- 1 root ext4 (sda3)
- Testa deduplicação e ordenação por confiança

### `no-labels.json`
- 1 disco, 2 partições
- UUIDs presentes, labels `null`
- Testa fallback para UUID/PARTUUID

### `removable-disk.json`
- 3 discos: sda (interno), sdb (USB GPT), sdc (SD MBR)
- Partições removíveis detectadas
- Testa `removable: true`, MBR (dos) em sdc

### `incomplete-data.json`
- 2 dispositivos: sda (completo), loop0 (squashfs, read-only)
- Dados ausentes: `fstype: null`, `uuid: null`
- Testa representação de desconhecido

### `luks-encrypted.json`
- 2 dispositivos: nvme0n1 (físico), dm-0 (mapper)
- LUKS root (dm-0 → btrfs), ESP clara (nvme0n1p1)
- Testa `crypto_LUKS`, device mapper, parent

---

## Fixtures de Reparo (`repair/`) — planejadas, não criadas neste checkpoint

Os exemplos abaixo descrevem a estrutura pretendida para fixtures de reparo; os arquivos JSON ainda não existem em `tests/fixtures/repair/`. Os testes de integração da Fase 9 constroem as estruturas sintéticas diretamente em memória (via `TestChroot` e helpers de `tests/common/mod.rs`) em vez de ler fixtures de disco.

### GRUB — `efi-at-efi-boot-separate.json`
```json
{
  "boot_environment": {
    "firmware_mode": "Uefi",
    "primary_bootloader": "Grub",
    "primary_esp": { "mountpoint": "/efi", "device_path": "/dev/nvme0n1p1" },
    "boot_layout": "SeparateBootEfi",
    "kernels": [{ "path": "/boot/vmlinuz-linux", "version": "6.12.1-arch1-1" }],
    "efi_boot_entries": [{ "label": "GRUB", "loader_path": "\\EFI\\GRUB\\grubx64.efi" }]
  },
  "installation_candidate": {
    "root_device": { "path": "/dev/nvme0n1p2", "filesystem": "Btrfs", "mountpoint": "/" },
    "boot_partitions": [],
    "kernel_paths": ["/boot/vmlinuz-linux"]
  },
  "chroot_fs": {
    "/efi/EFI/GRUB/grubx64.efi": "exists",
    "/boot/grub/grub.cfg": "exists",
    "/usr/bin/grub-install": "exists",
    "/usr/bin/grub-mkconfig": "exists",
    "/usr/lib/grub/x86_64-efi/": "dir_with_modules"
  }
}
```

### GRUB — `unified-boot-on-esp.json`
- `/boot` É a ESP (FAT32)
- `BootLayout::UnifiedBootOnEsp`
- GRUB instala em `/EFI/GRUB`, config em `/grub/grub.cfg`

### GRUB — `efi-at-boot-efi.json`
- ESP em `/boot/efi` (padrão Fedora/Ubuntu)
- `BootLayout::SeparateBootEfi`
- `--efi-directory=/boot/efi`, `--boot-directory=/boot`

### GRUB — `multiple-esps-linux.json`
- 2 ESPs Linux (sda1, sdb1), 1 Windows (sda2)
- Testa seleção explícita (não automática)
- Preserva `EFI/Microsoft` em ambas

### GRUB — `btrfs-subvolumes.json`
- Root btrfs com subvolumes `@`, `@home`, `@log`
- `subvol=@` no fstab
- Kernel em `/@/boot/vmlinuz-linux`

### GRUB — `luks-btrfs.json`
- LUKS aberto em `/dev/mapper/luks-root` → btrfs
- ESP clara não criptografada
- Chroot requer `/dev/mapper/luks-root` montado

### GRUB — `dual-boot-windows.json`
- Windows ESP (sda1) + Linux ESP (sda2) + root (sda3)
- `EFI/Microsoft/Boot/bootmgfw.efi` presente
- `EFI/BOOT/BOOTX64.EFI` presente (fallback compartilhado)
- **Regra**: Plano não toca em `EFI/Microsoft` nem `EFI/BOOT/BOOTX64.EFI`

### Limine — `efi-at-efi.json`
- `primary_bootloader: "Limine"`
- `BootLayout::EfiAtEfiBootSeparate`
- Entrada EFI existente: `\EFI\Limine\limine.efi`
- Config: `/efi/limine.conf` (único)
- Usa `/usr/bin/install -D -m 0644 /usr/share/limine/BOOTX64.EFI`

### Limine — `limine-config-variants.json`
- Múltiplos `limine.conf` detectados (em `/efi`, `/boot`)
- Plano falha se não houver exatamente 1 válido
- Testa validação de sintaxe (campo `path:`, `module_path:`)

### Limine — `btrfs-subvolumes.json`
- Similar ao GRUB mas para Limine
- Kernel paths resolvidos via subvolume

### Initramfs — `mkinitcpio-presets-standard.json`
- `/etc/mkinitcpio.conf`: `HOOKS=(base udev autodetect microcode modconf kms keyboard keymap console block filesystems fsck)`
- `/etc/mkinitcpio.d/linux.preset`: `default_image=/boot/initramfs-linux.img`, `fallback_image=/boot/initramfs-linux-fallback.img`
- Kernel: `6.12.1-arch1-1`
- Módulos em `/usr/lib/modules/6.12.1-arch1-1/`

### Initramfs — `mkinitcpio-multiple-kernels.json`
- 2 kernels: `linux` + `linux-lts`
- 2 presets: `linux.preset`, `linux-lts.preset`
- `-P` reconstrói ambos

### Initramfs — `mkinitcpio-with-fallback.json`
- Preset declara `fallback_image`
- Plano inclui `.old` backup para ambas

### Initramfs — `dracut-detected.json`
- `/usr/bin/dracut` existe, `/etc/dracut.conf.d/` existe
- `detect_support` retorna `true` mas `build_repair_plan` retorna `Unsupported`
- Documenta limitação: apenas `mkinitcpio` no primeiro incremento

---

## Fixtures de Injeção de Falha (`failure-injection/`)

### `esp-no-space.json`
- `primary_esp.free_space: 0` ou `minimum_bytes: 100MB` no preflight
- Espera: `PreflightRequirement::FreeSpace` falha, plano rejeitado

### `missing-uuid.json`
- Device sem UUID, fstab refere UUID inexistente
- Espera: Ambiguidade reportada, não assumida

### `mountpoint-busy.json`
- `/mnt/target` já montado (simulado via fixture de mountinfo)
- Espera: `MountSession` detecta conflito, falha preflight

### `efi-not-mounted.json`
- `primary_esp.mountpoint: null` ou mountpoint não em `/proc/self/mountinfo`
- Espera: `PreflightRequirement::MountPoint` falha

### `invalid-grub-config.json`
- `grub.cfg` com sintaxe inválida (unbalanced braces, missing menuentry)
- Espera: Validação semântica falha, rollback disparado

### `invalid-limine-config.json`
- `limine.conf` sem `:label`, `path:` vazio, sintaxe inválida
- Espera: `validate_limine_config` falha, plano rejeitado

### `missing-grub-install.json`
- `/usr/bin/grub-install` ausente no chroot
- Espera: `PreflightRequirement::CommandExists` falha

### `missing-mkinitcpio.json`
- `/usr/bin/mkinitcpio` ausente
- Espera: Plano initramfs rejeitado

### `command-timeout.json`
- Comando simulado com `sleep 10` + timeout 1s
- Espera: Process group morto, output limitado, estado `Failed`

### `concurrent-modification.json`
- Arquivo modificado entre re-validação e `rename` no rollback
- Usa hook `test_hook_inject_concurrent_modification` em `backup.rs`
- Espera: `failed_paths` reportado, erro primário preservado

---

## Como Estender Fixtures

1. **Gerar a partir de sistema real**:
   ```bash
   lsblk --json --output-all > tests/fixtures/lsblk/novo-cenario.json
   blkid -o json >> tests/fixtures/lsblk/novo-cenario.json
   ```

2. **Editar manualmente**: Remover dados sensíveis, simplificar, adicionar casos de borda

3. **Validar**: `cargo test --test lsblk_contract` deve passar

4. **Documentar**: Adicionar entrada neste arquivo com descrição e objetivo

---

## Convenções

- **Paths**: Usar `/dev/mock-*`, `/mock-*` para paths fictícios
- **UUIDs**: `mock-*`, `esp-*`, `root-*` (não UUIDs reais)
- **Tamanhos**: Potências de 2 (32MiB, 512MiB, 1GiB)
- **Labels**: Descritivos ("EFI", "SYSTEM", "ROOT", "HOME")
- **Versões kernel**: Formato real (`6.12.1-arch1-1`, `6.6.60-lts`)