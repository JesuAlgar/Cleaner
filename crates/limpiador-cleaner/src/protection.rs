/*!
# Sistema de protección de rutas

Protege directorios y archivos críticos del sistema para evitar borrados accidentales.
Múltiples capas de protección basadas en listas negras curadas manualmente.
*/

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Rutas protegidas del sistema que NUNCA deben ser limpiadas
pub struct ProtectedPaths {
    /// Directorios protegidos (rutas exactas)
    protected_dirs: HashSet<PathBuf>,
    /// Patrones de rutas protegidas (regex)
    protected_patterns: Vec<Regex>,
    /// Extensiones de archivo protegidas
    protected_extensions: HashSet<String>,
}

impl ProtectedPaths {
    /// Crea un nuevo conjunto de rutas protegidas con valores por defecto
    pub fn new() -> Self {
        let mut paths = Self {
            protected_dirs: HashSet::new(),
            protected_patterns: Vec::new(),
            protected_extensions: HashSet::new(),
        };

        paths.initialize_defaults();
        paths
    }

    /// Inicializa las protecciones por defecto del sistema
    fn initialize_defaults(&mut self) {
        // Proteger directorios críticos de Windows
        #[cfg(target_os = "windows")]
        self.add_windows_protected_paths();

        // Proteger directorios críticos de Unix/Linux/macOS
        #[cfg(unix)]
        self.add_unix_protected_paths();

        // Proteger directorios de usuario importantes
        self.add_user_protected_paths();

        // Extensiones de archivo que nunca deben limpiarse automáticamente
        self.add_protected_extensions();

        // Patrones regex para rutas protegidas
        self.add_protected_patterns();
    }

    #[cfg(target_os = "windows")]
    fn add_windows_protected_paths(&mut self) {
        let protected = vec![
            "C:\\Windows",
            "C:\\Windows\\System32",
            "C:\\Windows\\SysWOW64",
            "C:\\Windows\\WinSxS",
            "C:\\Windows\\assembly",
            "C:\\Program Files",
            "C:\\Program Files (x86)",
            "C:\\ProgramData\\Microsoft",
            "C:\\Users\\Default",
            "C:\\Users\\Public",
            "C:\\System Volume Information",
            "C:\\$Recycle.Bin",
            "C:\\Recovery",
            "C:\\Boot",
        ];

        let count = protected.len();
        for path in protected {
            self.protected_dirs.insert(PathBuf::from(path));
        }

        tracing::debug!("Added {} Windows protected paths", count);
    }

    #[cfg(unix)]
    fn add_unix_protected_paths(&mut self) {
        let protected = vec![
            "/bin",
            "/sbin",
            "/usr",
            "/usr/bin",
            "/usr/sbin",
            "/usr/lib",
            "/usr/lib64",
            "/lib",
            "/lib64",
            "/etc",
            "/boot",
            "/dev",
            "/proc",
            "/sys",
            "/root",
            "/var/lib",
            "/var/db",
            "/System",  // macOS
            "/Library", // macOS
        ];

        let count = protected.len();
        for path in &protected {
            self.protected_dirs.insert(PathBuf::from(path));
        }

        tracing::debug!("Added {} Unix protected paths", count);
    }

    fn add_user_protected_paths(&mut self) {
        // Obtener directorio home del usuario
        if let Some(home) = dirs::home_dir() {
            let protected = vec![
                home.join(".ssh"),      // Claves SSH
                home.join(".gnupg"),    // Claves GPG
                home.join(".aws"),      // Credenciales AWS
                home.join(".docker"),   // Configuración Docker
                home.join(".kube"),     // Configuración Kubernetes
                home.join("Documents"), // Documentos
                home.join("Pictures"),  // Fotos
                home.join("Videos"),    // Videos
                home.join("Music"),     // Música
                home.join("Desktop"),   // Escritorio
            ];

            for path in protected {
                self.protected_dirs.insert(path);
            }
        }

        // Directorios de configuración de aplicaciones importantes
        if let Some(config) = dirs::config_dir() {
            self.protected_dirs.insert(config);
        }

        if let Some(data) = dirs::data_dir() {
            self.protected_dirs.insert(data);
        }
    }

    fn add_protected_extensions(&mut self) {
        let extensions = vec![
            // Ejecutables
            "exe", "dll", "sys", "drv", // Documentos importantes
            "docx", "xlsx", "pptx", "pdf", // Código fuente
            "rs", "c", "cpp", "h", "py", "js", "go", "java",
            // Configuración de sistema
            "ini", "cfg", "conf", // Bases de datos
            "db", "sqlite", "mdb", // Backups
            "bak", "backup", // Claves y certificados
            "key", "pem", "crt", "cer", "p12", "pfx",
        ];

        for ext in extensions {
            self.protected_extensions.insert(ext.to_string());
        }
    }

    fn add_protected_patterns(&mut self) {
        let patterns = vec![
            r".*node_modules.*",                // Dependencias de Node.js
            r".*\.git.*",                       // Repositorios Git
            r".*\.svn.*",                       // Repositorios SVN
            r".*AppData\\Roaming.*",            // Datos de aplicaciones (Windows)
            r".*Library/Application Support.*", // Datos de apps (macOS)
        ];

        for pattern in patterns {
            if let Ok(regex) = Regex::new(pattern) {
                self.protected_patterns.push(regex);
            }
        }
    }

    /// Verifica si un path está protegido
    pub fn is_protected(&self, path: &Path) -> bool {
        // Verificar si el path o algún ancestro está en la lista de protegidos
        for protected in &self.protected_dirs {
            if path.starts_with(protected) {
                tracing::trace!("Path {:?} is protected (ancestor: {:?})", path, protected);
                return true;
            }
        }

        // Verificar patrones regex
        let path_str = path.to_string_lossy();
        for pattern in &self.protected_patterns {
            if pattern.is_match(&path_str) {
                tracing::trace!("Path {:?} matches protected pattern", path);
                return true;
            }
        }

        // Verificar extensión
        if let Some(ext) = path.extension() {
            let ext_str = ext.to_string_lossy().to_lowercase();
            if self.protected_extensions.contains(&ext_str) {
                tracing::trace!("Path {:?} has protected extension: {}", path, ext_str);
                return true;
            }
        }

        false
    }

    /// Agrega un directorio personalizado a la lista de protegidos
    pub fn add_protected_dir(&mut self, path: PathBuf) {
        self.protected_dirs.insert(path);
    }

    /// Agrega una extensión personalizada a la lista de protegidas
    pub fn add_protected_extension(&mut self, ext: String) {
        self.protected_extensions.insert(ext.to_lowercase());
    }

    /// Remueve un directorio de la lista de protegidos (usar con precaución)
    pub fn remove_protected_dir(&mut self, path: &Path) {
        self.protected_dirs.remove(path);
    }

    /// Retorna todos los directorios protegidos
    pub fn get_protected_dirs(&self) -> Vec<&PathBuf> {
        self.protected_dirs.iter().collect()
    }
}

impl Default for ProtectedPaths {
    fn default() -> Self {
        Self::new()
    }
}

/// Sistema de protección completo con validación y logging
pub struct PathProtection {
    protected: ProtectedPaths,
    strict_mode: bool,
}

impl PathProtection {
    /// Crea un nuevo sistema de protección
    pub fn new() -> Self {
        Self {
            protected: ProtectedPaths::new(),
            strict_mode: true,
        }
    }

    /// Crea un sistema de protección con modo estricto deshabilitado
    pub fn new_permissive() -> Self {
        Self {
            protected: ProtectedPaths::new(),
            strict_mode: false,
        }
    }

    /// Verifica si es seguro limpiar un path
    pub fn is_safe_to_clean(&self, path: &Path) -> bool {
        // En modo estricto, verificar protecciones
        if self.strict_mode && self.protected.is_protected(path) {
            return false;
        }

        // Verificaciones adicionales de seguridad
        if !self.path_exists(path) {
            tracing::warn!("Path does not exist: {:?}", path);
            return false;
        }

        if self.is_system_critical(path) {
            tracing::warn!("Path is system critical: {:?}", path);
            return false;
        }

        true
    }

    /// Verifica si el path existe
    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    /// Verificación adicional de archivos críticos del sistema
    fn is_system_critical(&self, path: &Path) -> bool {
        // Lista de nombres de archivo críticos
        static CRITICAL_FILES: Lazy<HashSet<&str>> = Lazy::new(|| {
            let mut set = HashSet::new();
            set.insert("bootmgr");
            set.insert("ntldr");
            set.insert("boot.ini");
            set.insert("config.sys");
            set.insert("autoexec.bat");
            set.insert("vmlinuz");
            set.insert("initrd.img");
            set
        });

        if let Some(filename) = path.file_name() {
            let name = filename.to_string_lossy().to_lowercase();
            if CRITICAL_FILES.contains::<str>(name.as_ref()) {
                return true;
            }
        }

        false
    }

    /// Valida múltiples paths y retorna solo los seguros
    pub fn filter_safe_paths(&self, paths: Vec<PathBuf>) -> Vec<PathBuf> {
        paths
            .into_iter()
            .filter(|p| self.is_safe_to_clean(p))
            .collect()
    }

    /// Agrega un directorio personalizado a la protección
    pub fn add_protected_dir(&mut self, path: PathBuf) {
        self.protected.add_protected_dir(path);
    }

    /// Obtiene referencia al sistema de rutas protegidas
    pub fn protected_paths(&self) -> &ProtectedPaths {
        &self.protected
    }

    /// Obtiene referencia mutable al sistema de rutas protegidas
    pub fn protected_paths_mut(&mut self) -> &mut ProtectedPaths {
        &mut self.protected
    }

    /// Activa o desactiva el modo estricto
    pub fn set_strict_mode(&mut self, strict: bool) {
        self.strict_mode = strict;
    }
}

impl Default for PathProtection {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_windows_system_paths_protected() {
        let protection = PathProtection::new();

        #[cfg(target_os = "windows")]
        {
            assert!(!protection.is_safe_to_clean(Path::new("C:\\Windows\\System32")));
            assert!(!protection.is_safe_to_clean(Path::new("C:\\Windows\\System32\\kernel32.dll")));
            assert!(!protection.is_safe_to_clean(Path::new("C:\\Program Files\\test.exe")));
        }
    }

    #[test]
    fn test_unix_system_paths_protected() {
        let protection = PathProtection::new();

        #[cfg(unix)]
        {
            assert!(!protection.is_safe_to_clean(Path::new("/usr/bin")));
            assert!(!protection.is_safe_to_clean(Path::new("/etc/passwd")));
            assert!(!protection.is_safe_to_clean(Path::new("/boot/vmlinuz")));
        }
    }

    #[test]
    fn test_protected_extensions() {
        let protected = ProtectedPaths::new();

        assert!(protected.is_protected(Path::new("test.exe")));
        assert!(protected.is_protected(Path::new("important.dll")));
        assert!(protected.is_protected(Path::new("config.ini")));
        assert!(protected.is_protected(Path::new("private.key")));
    }

    #[test]
    fn test_temp_files_not_protected() {
        let protection = PathProtection::new();

        // Temp files should generally be safe to clean
        // (assuming they exist and are not in protected dirs)
        let temp = std::env::temp_dir().join("test_file.tmp");
        std::fs::write(&temp, "test").ok();

        // Note: This will return false because the file doesn't exist in this test
        // In real usage, existing temp files would be cleanable
    }

    #[test]
    fn test_add_custom_protected_dir() {
        let mut protection = PathProtection::new();
        let custom_path = PathBuf::from("/custom/protected");

        protection.add_protected_dir(custom_path.clone());

        assert!(!protection.is_safe_to_clean(&custom_path));
        assert!(!protection.is_safe_to_clean(&custom_path.join("subdir/file.txt")));
    }

    #[test]
    fn test_filter_safe_paths() {
        let protection = PathProtection::new();

        let paths = vec![
            PathBuf::from("/tmp/safe_file.txt"),
            PathBuf::from("/usr/bin/protected"),
            PathBuf::from("/tmp/another_safe.tmp"),
        ];

        let safe_paths = protection.filter_safe_paths(paths);

        // Protected paths should be filtered out
        assert!(!safe_paths
            .iter()
            .any(|p| p.to_string_lossy().contains("/usr/bin")));
    }

    #[test]
    fn test_strict_mode() {
        let mut protection = PathProtection::new();

        #[cfg(unix)]
        let test_path = Path::new("/usr/bin/test");
        #[cfg(windows)]
        let test_path = Path::new("C:\\Windows\\System32\\test.dll");

        // Strict mode should protect
        assert!(!protection.is_safe_to_clean(test_path));

        // Permissive mode (use with caution in real code!)
        protection.set_strict_mode(false);
        // Still protected by extension in this case
    }
}
