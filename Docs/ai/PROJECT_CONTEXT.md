# Contexto essencial

- **Objetivo:** diagnosticar instalações Linux e orientar recuperação sem presumir o estado da máquina nem sacrificar dados.
- **Prioridade:** CachyOS e Arch Linux. Outras distribuições e configurações só são suportadas quando houver implementação e evidência.
- **Separação central:** diagnóstico somente leitura; operações mutáveis exigem plano, backup e confirmação explícita.
- **Boot:** GRUB, Limine e systemd-boot são considerados; detecte o instalado. Não deduza o bootloader de uma configuração padrão do instalador.
- **Montagens:** `/boot`, `/efi` e `/boot/efi` são possibilidades distintas. Confirme a configuração real antes de montar ou reparar.
- **Comandos:** execute binários com argumentos separados; nunca interpolar entrada em uma shell.
- **Dados sensíveis:** sanitizar logs e relatórios. Conteúdo bruto de configuração pode conter segredos.
- **Testes:** fixtures, mocks, VMs descartáveis e diretórios temporários; nunca discos reais do desenvolvedor.
- `Sources/` contém projetos e referências independentes; use-os como fontes, não como parte implícita do crate.

O código e o status atual têm precedência sobre planos e descrições históricas. As preferências persistentes ficam em [`PROJECT_PREFERENCES.md`](PROJECT_PREFERENCES.md). Para decisões de segurança, consulte [`../architecture/PRIVILEGE_MODEL.md`](../architecture/PRIVILEGE_MODEL.md); para detalhes específicos, use [`DOCUMENTATION_MAP.md`](DOCUMENTATION_MAP.md).
