/*!
# Symbolic Links and Hardlinks Analyzer

Analiza enlaces simbólicos y hardlinks en el sistema de archivos para:
- Detectar enlaces rotos
- Identificar cadenas de enlaces
- Encontrar hardlinks duplicados
- Resolver targets de enlaces
- Optimizar almacenamiento mediante hardlinks

## Plataformas

- **Windows**: Soporte para symlinks, hardlinks, y junction points
- **Unix**: Soporte completo para symlinks y hardlinks
*/

use limpiador_core::{FileEntry, FileSize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// Tipo de enlace
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkType {
    /// Enlace simbólico
    Symlink,
    /// Hardlink (múltiples nombres para el mismo inodo)
    Hardlink,
    /// Junction point (solo Windows)
    #[cfg(target_os = "windows")]
    Junction,
}

/// Información de un enlace
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkInfo {
    pub path: PathBuf,
    pub link_type: LinkType,
    pub target: Option<PathBuf>,
    pub is_broken: bool,
    pub inode: Option<u64>,
    pub nlinks: u64, // Número de hardlinks al mismo inodo
}

/// Grupo de hardlinks (archivos que apuntan al mismo inodo)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardlinkGroup {
    pub inode: u64,
    pub paths: Vec<PathBuf>,
    pub file_size: u64,
    pub potential_savings: u64, // Espacio que se ahorraría si no fueran hardlinks
}

/// Cadena de enlaces simbólicos
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymlinkChain {
    pub start_path: PathBuf,
    pub chain: Vec<PathBuf>,
    pub final_target: Option<PathBuf>,
    pub is_circular: bool,
    pub is_broken: bool,
}

/// Reporte de análisis de enlaces
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinksReport {
    pub total_links: usize,
    pub symlinks: Vec<LinkInfo>,
    pub hardlink_groups: Vec<HardlinkGroup>,
    pub broken_links: Vec<LinkInfo>,
    pub symlink_chains: Vec<SymlinkChain>,
    pub total_hardlink_savings: u64,
}

/// Analizador de enlaces
pub struct LinksAnalyzer {
    follow_depth: usize,
    detect_circular: bool,
}

impl LinksAnalyzer {
    pub fn new() -> Self {
        Self {
            follow_depth: 10,
            detect_circular: true,
        }
    }

    pub fn with_follow_depth(mut self, depth: usize) -> Self {
        self.follow_depth = depth;
        self
    }

    /// Analiza enlaces en un conjunto de archivos
    pub fn analyze_files(&self, files: &[FileEntry]) -> limpiador_core::Result<LinksReport> {
        info!("Analizando enlaces de {} archivos", files.len());

        let mut symlinks = Vec::new();
        let mut all_links = Vec::new();
        let mut inode_map: HashMap<u64, Vec<PathBuf>> = HashMap::new();

        for file in files {
            if let Ok(link_info) = self.analyze_link(file.path.as_path()) {
                all_links.push(link_info.clone());

                match link_info.link_type {
                    LinkType::Symlink => {
                        symlinks.push(link_info.clone());
                    }
                    LinkType::Hardlink => {
                        if let Some(inode) = link_info.inode {
                            inode_map
                                .entry(inode)
                                .or_default()
                                .push(file.path.to_path_buf());
                        }
                    }
                    #[cfg(target_os = "windows")]
                    LinkType::Junction => {
                        symlinks.push(link_info.clone());
                    }
                }
            }
        }

        // Identificar enlaces rotos
        let broken_links: Vec<LinkInfo> =
            all_links.iter().filter(|l| l.is_broken).cloned().collect();

        // Crear grupos de hardlinks
        let mut hardlink_groups = Vec::new();
        for (inode, paths) in inode_map {
            if paths.len() > 1 {
                let file_size = paths
                    .first()
                    .and_then(|p| fs::metadata(p).ok())
                    .map(|m| m.len())
                    .unwrap_or(0);

                let potential_savings = file_size * (paths.len() as u64 - 1);

                hardlink_groups.push(HardlinkGroup {
                    inode,
                    paths,
                    file_size,
                    potential_savings,
                });
            }
        }

        // Ordenar grupos por ahorro potencial
        hardlink_groups.sort_by(|a, b| b.potential_savings.cmp(&a.potential_savings));

        // Analizar cadenas de symlinks
        let symlink_chains = self.analyze_symlink_chains(&symlinks);

        // Calcular ahorros totales
        let total_hardlink_savings: u64 = hardlink_groups.iter().map(|g| g.potential_savings).sum();

        Ok(LinksReport {
            total_links: all_links.len(),
            symlinks,
            hardlink_groups,
            broken_links,
            symlink_chains,
            total_hardlink_savings,
        })
    }

    /// Analiza un enlace individual
    pub fn analyze_link(&self, path: &Path) -> limpiador_core::Result<LinkInfo> {
        let metadata = fs::symlink_metadata(path)
            .map_err(|e| limpiador_core::Error::Other(format!("Error al leer metadata: {}", e)))?;

        let file_type = metadata.file_type();

        // Detectar tipo de enlace
        let link_type = if file_type.is_symlink() {
            #[cfg(target_os = "windows")]
            {
                // En Windows, distinguir entre symlink y junction
                if self.is_junction(path) {
                    LinkType::Junction
                } else {
                    LinkType::Symlink
                }
            }

            #[cfg(not(target_os = "windows"))]
            {
                LinkType::Symlink
            }
        } else {
            // Verificar si es hardlink (múltiples enlaces al mismo inodo)
            LinkType::Hardlink
        };

        // Obtener target si es symlink
        let target = if file_type.is_symlink() {
            fs::read_link(path).ok()
        } else {
            None
        };

        // Verificar si está roto
        let is_broken = if let Some(ref t) = target {
            !t.exists() && !self.resolve_relative_target(path, t).exists()
        } else {
            false
        };

        // Obtener información de inodo
        #[cfg(unix)]
        let (inode, nlinks) = {
            use std::os::unix::fs::MetadataExt;
            (Some(metadata.ino()), metadata.nlink())
        };

        #[cfg(windows)]
        let (inode, nlinks) = match Self::windows_inode_and_links(path) {
            Some((inode, links)) => (Some(inode), links),
            None => (None, 1),
        };

        #[cfg(not(any(unix, windows)))]
        let (inode, nlinks) = (None, 1);

        Ok(LinkInfo {
            path: path.to_path_buf(),
            link_type,
            target,
            is_broken,
            inode,
            nlinks,
        })
    }

    #[cfg(windows)]
    fn windows_inode_and_links(path: &Path) -> Option<(u64, u64)> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
            FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_EXISTING,
        };

        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();

        let desired_access = FILE_GENERIC_READ.0;
        let share_mode =
            FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);
        let flags =
            FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0 | FILE_FLAG_BACKUP_SEMANTICS.0);

        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                desired_access,
                share_mode,
                None,
                OPEN_EXISTING,
                flags,
                HANDLE::default(),
            )
        }
        .ok()?;

        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let success = unsafe { GetFileInformationByHandle(handle, &mut info) }.is_ok();

        unsafe {
            let _ = CloseHandle(handle);
        };

        if !success {
            return None;
        }

        let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
        let links = info.nNumberOfLinks.max(1) as u64;
        Some((index, links))
    }

    /// Verifica si un path es un junction point (Windows)
    #[cfg(target_os = "windows")]
    fn is_junction(&self, path: &Path) -> bool {
        use std::os::windows::fs::MetadataExt;

        if let Ok(metadata) = fs::symlink_metadata(path) {
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        } else {
            false
        }
    }

    /// Resuelve un target relativo a un symlink
    fn resolve_relative_target(&self, link_path: &Path, target: &Path) -> PathBuf {
        if target.is_absolute() {
            target.to_path_buf()
        } else if let Some(parent) = link_path.parent() {
            parent.join(target)
        } else {
            target.to_path_buf()
        }
    }

    /// Analiza cadenas de symlinks
    fn analyze_symlink_chains(&self, symlinks: &[LinkInfo]) -> Vec<SymlinkChain> {
        let mut chains = Vec::new();

        for symlink in symlinks {
            if let Some(ref target) = symlink.target {
                let chain = self.follow_symlink_chain(&symlink.path, self.follow_depth);

                if chain.len() > 1 || chain.first().map(|p| p != target).unwrap_or(true) {
                    let is_circular = self.is_circular_chain(&chain);
                    let is_broken = chain.last().map(|p| !p.exists()).unwrap_or(true);

                    chains.push(SymlinkChain {
                        start_path: symlink.path.clone(),
                        chain: chain.clone(),
                        final_target: if !is_circular && !is_broken {
                            chain.last().cloned()
                        } else {
                            None
                        },
                        is_circular,
                        is_broken,
                    });
                }
            }
        }

        chains
    }

    /// Sigue una cadena de symlinks
    fn follow_symlink_chain(&self, start: &Path, max_depth: usize) -> Vec<PathBuf> {
        let mut chain = vec![start.to_path_buf()];
        let mut current = start.to_path_buf();

        for _ in 0..max_depth {
            match fs::read_link(&current) {
                Ok(target) => {
                    let resolved = self.resolve_relative_target(&current, &target);

                    // Detectar ciclos
                    if chain.contains(&resolved) {
                        chain.push(resolved);
                        break;
                    }

                    chain.push(resolved.clone());
                    current = resolved;

                    // Si no es un symlink, hemos llegado al final
                    if fs::symlink_metadata(&current)
                        .map(|m| !m.file_type().is_symlink())
                        .unwrap_or(true)
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }

        chain
    }

    /// Verifica si una cadena es circular
    fn is_circular_chain(&self, chain: &[PathBuf]) -> bool {
        if chain.len() < 2 {
            return false;
        }

        let last = chain.last().unwrap();
        chain.iter().take(chain.len() - 1).any(|p| p == last)
    }

    /// Encuentra hardlinks duplicados que podrían consolidarse
    pub fn find_consolidation_opportunities(&self, report: &LinksReport) -> Vec<HardlinkGroup> {
        report
            .hardlink_groups
            .iter()
            .filter(|g| g.paths.len() > 2) // Más de 2 hardlinks
            .cloned()
            .collect()
    }

    /// Sugiere crear hardlinks para archivos idénticos
    pub fn suggest_hardlinks(
        &self,
        files: &[FileEntry],
    ) -> limpiador_core::Result<Vec<(PathBuf, PathBuf)>> {
        // Agrupar archivos por contenido (hash)
        let mut hash_map: HashMap<String, Vec<PathBuf>> = HashMap::new();

        for file in files {
            if let Ok(hash) = self.calculate_file_hash(file.path.as_path()) {
                hash_map
                    .entry(hash)
                    .or_default()
                    .push(file.path.to_path_buf());
            }
        }

        // Generar sugerencias (primer archivo es el original, resto son candidatos a hardlink)
        let mut suggestions = Vec::new();

        for (_hash, paths) in hash_map {
            if paths.len() > 1 {
                let original = &paths[0];
                for candidate in &paths[1..] {
                    suggestions.push((original.clone(), candidate.clone()));
                }
            }
        }

        Ok(suggestions)
    }

    /// Calcula el hash de un archivo
    fn calculate_file_hash(&self, path: &Path) -> limpiador_core::Result<String> {
        use blake3::Hasher;

        let data = fs::read(path)
            .map_err(|e| limpiador_core::Error::Other(format!("Error al leer archivo: {}", e)))?;

        let mut hasher = Hasher::new();
        hasher.update(&data);

        Ok(hasher.finalize().to_hex().to_string())
    }
}

impl Default for LinksAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_analyzer_creation() {
        let analyzer = LinksAnalyzer::new();
        assert_eq!(analyzer.follow_depth, 10);
        assert!(analyzer.detect_circular);
    }

    #[test]
    fn test_circular_detection() {
        let analyzer = LinksAnalyzer::new();

        let circular = vec![
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/c"),
            PathBuf::from("/a"), // Vuelve a /a
        ];

        assert!(analyzer.is_circular_chain(&circular));

        let non_circular = vec![
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/c"),
        ];

        assert!(!analyzer.is_circular_chain(&non_circular));
    }
}
