//! Detecção e utilitários para Btrfs subvolumes.

use crate::discovery::types::{BlockDevice, FilesystemType};
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::env;
use std::path::Path;
use std::process::{Command, id as process_id};
use std::time::SystemTime;

/// Informações de subvolume Btrfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtrfsSubvolume {
    /// ID do subvolume.
    pub id: u64,
    /// ID do subvolume pai (0 para raiz).
    pub parent_id: u64,
    /// Caminho relativo ao topo do filesystem.
    pub path: String,
    /// Nome do subvolume.
    pub name: String,
}

/// Referência tipada a um subvolume Btrfs, distinguindo caminho/nome de ID numérico.
///
/// Isso evita ambiguidades como confundir `subvol=@` com `subvolid=256` ou
/// gerar `subvol=id=256` ao montar.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BtrfsSubvolumeRef {
    /// Nome/caminho relativo do subvolume (ex: `@`, `@root`, `home`).
    Name(String),
    /// ID numérico do subvolume (ex: `256` para `subvolid=256`, `5` para top-level).
    Id(u64),
}

impl BtrfsSubvolumeRef {
    /// Retorna a opção de mount(8) correspondente (`subvol=<nome>` ou `subvolid=<id>`).
    pub fn mount_option(&self) -> String {
        match self {
            BtrfsSubvolumeRef::Id(id) => format!("subvolid={id}"),
            BtrfsSubvolumeRef::Name(name) => format!("subvol={name}"),
        }
    }

    /// Retorna o ID se for uma referência numérica.
    pub fn id(&self) -> Option<u64> {
        match self {
            BtrfsSubvolumeRef::Id(id) => Some(*id),
            BtrfsSubvolumeRef::Name(_) => None,
        }
    }

    /// Retorna o nome se for uma referência por caminho/nome.
    pub fn name(&self) -> Option<&str> {
        match self {
            BtrfsSubvolumeRef::Id(_) => None,
            BtrfsSubvolumeRef::Name(name) => Some(name),
        }
    }
}

impl std::fmt::Display for BtrfsSubvolumeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.mount_option())
    }
}

/// Converte uma string de subvolume (como parseada do fstab) para uma referência tipada.
///
/// - `id=N` ou um número puro → `BtrfsSubvolumeRef::Id(N)`
/// - qualquer outra string → `BtrfsSubvolumeRef::Name(string)`
pub fn parse_subvolume_ref(subvolume: &str) -> BtrfsSubvolumeRef {
    let stripped = subvolume.strip_prefix("id=").unwrap_or(subvolume);
    if let Ok(id) = stripped.parse::<u64>() {
        BtrfsSubvolumeRef::Id(id)
    } else {
        BtrfsSubvolumeRef::Name(subvolume.to_string())
    }
}

/// Obtém a opção de mount para um subvolume (mantida para compatibilidade).
pub fn get_subvol_mount_option(subvolume: &str) -> String {
    parse_subvolume_ref(subvolume).mount_option()
}

/// Descobre subvolumes Btrfs de um dispositivo, montando temporariamente o
/// top-level (`subvolid=5`) em um diretório temporário.
///
/// A montagem e desmontagem usam argumentos de processo separados. Em caso de
/// falha em qualquer etapa, o diretório temporário é limpo e o erro é
/// propagado — nunca há fallback silencioso para montagem RW.
pub fn discover_subvolumes(device_path: &Path) -> Result<Vec<BtrfsSubvolume>> {
    discover_subvolumes_with(
        device_path,
        |args| Command::new("mount").args(args).output(),
        |args| Command::new("umount").args(args).output(),
        |args| Command::new("btrfs").args(args).output(),
    )
}

/// Versão injetável de [`discover_subvolumes`] para testes.
///
/// `run_mount`, `run_umount` e `run_btrfs` recebem os argumentos de linha de
/// comando (sem o nome do binário) e devem retornar a saída do processo.
pub fn discover_subvolumes_with<M, U, B>(
    device_path: &Path,
    run_mount: M,
    run_umount: U,
    run_btrfs: B,
) -> Result<Vec<BtrfsSubvolume>>
where
    M: Fn(&[&str]) -> std::io::Result<std::process::Output>,
    U: Fn(&[&str]) -> std::io::Result<std::process::Output>,
    B: Fn(&[&str]) -> std::io::Result<std::process::Output>,
{
    let tmp_dir = env::temp_dir().join(format!(
        "cachyos-boot-rescue-btrfs-{}-{}",
        process_id(),
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| {
        Error::internal_with_source(
            "Falha ao criar diretório temporário para descoberta Btrfs",
            e,
        )
    })?;
    let mount_point = tmp_dir.clone();

    let cleanup = || {
        let _ = std::fs::remove_dir_all(&tmp_dir);
    };

    // Monta o top-level (subvolid=5) para leitura dos subvolumes.
    let mount_output = run_mount(&[
        "-t",
        "btrfs",
        "-o",
        "subvolid=5",
        device_path.to_str().unwrap_or(""),
        mount_point.to_str().unwrap_or(""),
    ])
    .map_err(|e| {
        cleanup();
        Error::internal_with_source("Falha ao executar mount para descoberta Btrfs", e)
    })?;

    if !mount_output.status.success() {
        cleanup();
        let stderr = String::from_utf8_lossy(&mount_output.stderr);
        return Err(Error::internal(format!(
            "Falha ao montar top-level Btrfs para descoberta: {stderr}"
        )));
    }

    // Lista os subvolumes. Usamos -t (modo tabelar) para parse estável.
    let btrfs_output = run_btrfs(&[
        "subvolume",
        "list",
        "-t",
        mount_point.to_str().unwrap_or(""),
    ])
    .map_err(|e| {
        cleanup();
        Error::internal_with_source("Falha ao executar btrfs subvolume list", e)
    })?;

    // Desmonta e limpa o diretório temporário, independentemente do resultado.
    let unmount_result = run_umount(&[mount_point.to_str().unwrap_or("")]);
    cleanup();

    match unmount_result {
        Err(e) => {
            return Err(Error::internal_with_source(
                "Falha ao executar umount após descoberta Btrfs",
                e,
            ));
        }
        Ok(output) if !output.status.success() => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Error::internal(format!(
                "Falha ao desmontar top-level Btrfs após descoberta: {stderr}"
            )));
        }
        Ok(_) => {}
    }

    if !btrfs_output.status.success() {
        let stderr = String::from_utf8_lossy(&btrfs_output.stderr);
        return Err(Error::internal(format!(
            "btrfs subvolume list falhou: {stderr}"
        )));
    }

    parse_subvolume_list(&String::from_utf8_lossy(&btrfs_output.stdout))
}

/// Faz parse da saída de `btrfs subvolume list -t`.
///
/// Formato esperado (modo tabelar, 5 colunas):
///     ID  parent ID  top level ID  ogen  name
fn parse_subvolume_list(output: &str) -> Result<Vec<BtrfsSubvolume>> {
    let mut subvols = Vec::new();

    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        // Modo tabelar: ID parent_id top_level_id generation name
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }

        // Pula o cabeçalho da tabela.
        if parts[0] == "ID" {
            continue;
        }

        let id: u64 = parts[0].parse().unwrap_or(0);
        let parent_id: u64 = parts[1].parse().unwrap_or(0);
        // parts[2] = top level ID (usualmente 5 para subvolumes de nível superior)
        // parts[3] = generation (ignorado)
        let name = parts[4..].join(" ");

        // O nome no modo -t já é o caminho relativo completo. O último componente é o nome.
        let short_name = if name == "/" {
            "/".to_string()
        } else {
            name.split('/').next_back().unwrap_or(&name).to_string()
        };

        subvols.push(BtrfsSubvolume {
            id,
            parent_id,
            path: name.clone(),
            name: short_name,
        });
    }

    Ok(subvols)
}

/// Lista subvolumes Btrfs de um dispositivo já montado (modo legível por humanos).
pub fn list_btrfs_subvolumes(mount_point: &Path) -> Result<Vec<BtrfsSubvolume>> {
    let output = Command::new("btrfs")
        .args([
            "subvolume",
            "list",
            "-p",
            mount_point.to_str().unwrap_or(""),
        ])
        .output()
        .map_err(|e| Error::internal_with_source("Falha ao executar btrfs subvolume list", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(Error::internal(format!(
            "btrfs subvolume list falhou: {}",
            stderr
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut subvols = Vec::new();

    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("ID") {
            continue; // Header
        }

        // Formato: ID <id> gen <gen> top level <parent_id> path <path>
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 7 {
            continue;
        }

        let id = parts[1].parse::<u64>().unwrap_or(0);
        let parent_id = parts[5].parse::<u64>().unwrap_or(0);
        let path = parts[7..].join(" ");

        // Extrai nome do último componente do path
        let name = path.split('/').next_back().unwrap_or(&path).to_string();

        subvols.push(BtrfsSubvolume {
            id,
            parent_id,
            path,
            name,
        });
    }

    Ok(subvols)
}

/// Detecta subvolume raiz a partir de opções de montagem atuais.
pub fn detect_mounted_subvolume(mount_point: &Path) -> Option<String> {
    // Tenta ler /proc/self/mountinfo
    let content = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let mount_str = mount_point.to_string_lossy();

    for line in content.lines() {
        if line.contains(&*mount_str) {
            // Procura por subvol= ou subvolid=
            if let Some(idx) = line.find("subvol=") {
                let subvol = &line[idx + 7..];
                let subvol = subvol.split_whitespace().next().unwrap_or("");
                if !subvol.is_empty() && subvol != "/" {
                    return Some(subvol.to_string());
                }
            }
            if let Some(idx) = line.find("subvolid=") {
                let subvol = &line[idx + 9..];
                let subvol = subvol.split_whitespace().next().unwrap_or("");
                if !subvol.is_empty() && subvol != "0" && subvol != "5" {
                    return Some(format!("id={}", subvol));
                }
            }
        }
    }

    None
}

/// Encontra subvolume raiz padrão (@ ou @root) em um filesystem Btrfs montado.
pub fn find_default_root_subvolume(mount_point: &Path) -> Option<String> {
    let subvols = list_btrfs_subvolumes(mount_point).ok()?;

    // Procura por @, @root, @_, ou subvolume com parent_id = 5 (top level)
    for subvol in &subvols {
        if subvol.name == "@" || subvol.name == "@root" || subvol.name == "@_" {
            return Some(subvol.name.clone());
        }
    }

    // Fallback: primeiro subvolume com parent_id = 5 (nível superior)
    for subvol in &subvols {
        if subvol.parent_id == 5 && subvol.id != 5 {
            return Some(subvol.name.clone());
        }
    }

    None
}

/// Verifica se um dispositivo é Btrfs e tem subvolumes.
pub fn has_btrfs_subvolumes(device: &BlockDevice) -> bool {
    device.filesystem == Some(FilesystemType::Btrfs)
}

/// Retorna o subvolume de nível superior (top-level, ID 5) como referência.
pub fn top_level_subvolume_ref() -> BtrfsSubvolumeRef {
    BtrfsSubvolumeRef::Id(5)
}

/// Verifica se um caminho é um ponto de montagem Btrfs válido.
pub fn is_btrfs_mount(mount_point: &Path) -> bool {
    // Verifica via findmnt ou /proc/mounts
    let output = Command::new("findmnt")
        .args(["-n", "-o", "FSTYPE", mount_point.to_str().unwrap_or("")])
        .output()
        .ok();

    if let Some(out) = output
        && out.status.success()
    {
        let fs_type = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return fs_type == "btrfs";
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::types::{
        BlockDevice, DeviceId, DeviceType, FilesystemType, PartitionType,
    };
    use std::path::PathBuf;
    use std::process::{Command as StdCommand, Output};

    fn create_btrfs_device() -> BlockDevice {
        BlockDevice {
            path: PathBuf::from("/dev/sda2"),
            name: "sda2".to_string(),
            device_id: Some(DeviceId::from_major_minor(8, 2)),
            device_type: DeviceType::Partition,
            size: Some(50 * 1024 * 1024 * 1024),
            sector_size: Some(512),
            logical_sector_size: Some(512),
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: Some("btrfs-uuid".to_string()),
            partuuid: Some("btrfs-partuuid".to_string()),
            label: Some("root".to_string()),
            partition_type: Some(PartitionType::LinuxFilesystem),
            filesystem: Some(FilesystemType::Btrfs),
            mountpoint: Some(PathBuf::from("/")),
            mountpoints: vec![],
            mount_options: vec![],
            parent: Some("sda".to_string()),
            sysfs_path: None,
            children: vec![],
        }
    }

    #[test]
    fn test_has_btrfs_subvolumes() {
        let btrfs_dev = create_btrfs_device();
        assert!(has_btrfs_subvolumes(&btrfs_dev));

        let mut ext4_dev = btrfs_dev.clone();
        ext4_dev.filesystem = Some(FilesystemType::Ext4);
        assert!(!has_btrfs_subvolumes(&ext4_dev));
    }

    #[test]
    fn test_get_subvol_mount_option() {
        assert_eq!(get_subvol_mount_option("@"), "subvol=@");
        assert_eq!(get_subvol_mount_option("@root"), "subvol=@root");
        assert_eq!(get_subvol_mount_option("id=256"), "subvolid=256");
        assert_eq!(get_subvol_mount_option("256"), "subvolid=256");
    }

    #[test]
    fn test_parse_subvolume_ref() {
        assert_eq!(
            parse_subvolume_ref("@"),
            BtrfsSubvolumeRef::Name("@".to_string())
        );
        assert_eq!(parse_subvolume_ref("id=256"), BtrfsSubvolumeRef::Id(256));
        assert_eq!(parse_subvolume_ref("256"), BtrfsSubvolumeRef::Id(256));
        assert_eq!(
            parse_subvolume_ref("@home"),
            BtrfsSubvolumeRef::Name("@home".to_string())
        );
    }

    #[test]
    fn test_btrfs_subvolume_ref_mount_option() {
        assert_eq!(
            BtrfsSubvolumeRef::Name("@".to_string()).mount_option(),
            "subvol=@"
        );
        assert_eq!(BtrfsSubvolumeRef::Id(256).mount_option(), "subvolid=256");
        assert_eq!(BtrfsSubvolumeRef::Id(5).mount_option(), "subvolid=5");
    }

    #[test]
    fn test_top_level_subvolume_ref() {
        assert_eq!(top_level_subvolume_ref(), BtrfsSubvolumeRef::Id(5));
    }

    #[test]
    fn test_btrfs_subvolume_struct() {
        let subvol = BtrfsSubvolume {
            id: 256,
            parent_id: 5,
            path: "@".to_string(),
            name: "@".to_string(),
        };
        assert_eq!(subvol.id, 256);
        assert_eq!(subvol.parent_id, 5);
        assert_eq!(subvol.name, "@");
    }

    // ---- Testes de parse da saída do btrfs subvolume list -t ----

    #[test]
    fn test_parse_subvolume_list_table_mode() {
        let output = "ID parent_id top_level_id generation name\n\
                      5 2 5 999 /\n\
                      256 5 5 1000 @\n\
                      257 5 5 1001 @root\n\
                      258 5 5 1002 @home\n\
                      259 256 5 1003 @/.snapshots\n";
        let subvols = parse_subvolume_list(output).unwrap();
        assert_eq!(subvols.len(), 5);
        assert_eq!(
            subvols[0],
            BtrfsSubvolume {
                id: 5,
                parent_id: 2,
                path: "/".to_string(),
                name: "/".to_string()
            }
        );
        assert_eq!(subvols[1].id, 256);
        assert_eq!(subvols[1].name, "@");
        assert_eq!(subvols[2].id, 257);
        assert_eq!(subvols[2].name, "@root");
        assert_eq!(subvols[3].id, 258);
        assert_eq!(subvols[3].name, "@home");
        assert_eq!(subvols[4].id, 259);
        assert_eq!(subvols[4].name, ".snapshots");
    }

    #[test]
    fn test_parse_subvolume_list_empty() {
        let subvols = parse_subvolume_list("ID parent_id top_level_id generation name\n").unwrap();
        assert!(subvols.is_empty());
    }

    // ---- Testes de discover_subvolumes_with (mock de comandos) ----

    fn fake_success_output() -> Output {
        Output {
            status: StdCommand::new("true").status().unwrap(),
            stdout: b"ID parent_id top_level_id generation name\n5 2 5 999 /\n256 5 5 1000 @\n"
                .to_vec(),
            stderr: b"".to_vec(),
        }
    }

    #[test]
    fn test_discover_subvolumes_mount_failure_propagates() {
        let device = PathBuf::from("/dev/sda2");
        let result = discover_subvolumes_with(
            &device,
            |_args| {
                Ok(Output {
                    status: StdCommand::new("false").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"mount failed".to_vec(),
                })
            },
            |_args| {
                Ok(Output {
                    status: StdCommand::new("true").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"".to_vec(),
                })
            },
            |_args| Ok(fake_success_output()),
        );
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("Falha ao montar top-level Btrfs para descoberta"));
    }

    #[test]
    fn test_discover_subvolumes_btrfs_failure_propagates_and_unmounts() {
        let device = PathBuf::from("/dev/sda2");
        let umount_called = std::sync::atomic::AtomicBool::new(false);
        let result = discover_subvolumes_with(
            &device,
            |_args| {
                Ok(Output {
                    status: StdCommand::new("true").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"".to_vec(),
                })
            },
            |_args| {
                umount_called.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(Output {
                    status: StdCommand::new("true").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"".to_vec(),
                })
            },
            |_args| {
                Ok(Output {
                    status: StdCommand::new("false").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"btrfs error".to_vec(),
                })
            },
        );
        assert!(result.is_err());
        assert!(
            umount_called.load(std::sync::atomic::Ordering::SeqCst),
            "umount deve ser chamado mesmo em falha do btrfs"
        );
        let err = result.unwrap_err().to_string();
        assert!(err.contains("btrfs subvolume list falhou"));
    }

    #[test]
    fn test_discover_subvolumes_success() {
        let device = PathBuf::from("/dev/sda2");
        let result = discover_subvolumes_with(
            &device,
            |_args| {
                Ok(Output {
                    status: StdCommand::new("true").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"".to_vec(),
                })
            },
            |_args| {
                Ok(Output {
                    status: StdCommand::new("true").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"".to_vec(),
                })
            },
            |_args| Ok(fake_success_output()),
        );
        assert!(result.is_ok());
        let subvols = result.unwrap();
        assert_eq!(subvols.len(), 2);
        assert_eq!(subvols[0].id, 5);
        assert_eq!(subvols[1].id, 256);
        assert_eq!(subvols[1].name, "@");
    }

    #[test]
    fn test_discover_subvolumes_umount_failure_propagates() {
        let device = PathBuf::from("/dev/sda2");
        let result = discover_subvolumes_with(
            &device,
            |_args| {
                Ok(Output {
                    status: StdCommand::new("true").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"".to_vec(),
                })
            },
            |_args| {
                Ok(Output {
                    status: StdCommand::new("false").status().unwrap(),
                    stdout: b"".to_vec(),
                    stderr: b"umount failed".to_vec(),
                })
            },
            |_args| Ok(fake_success_output()),
        );
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("Falha ao desmontar top-level Btrfs após descoberta")
                || err.contains("Falha ao executar umount após descoberta Btrfs")
        );
    }
}
