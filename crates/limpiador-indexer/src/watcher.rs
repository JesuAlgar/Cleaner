/*!
# File Watcher

Monitoreo de cambios en el sistema de archivos para escaneo incremental.
Usa notify (inotify/FSEvents/ReadDirectoryChangesW según plataforma).
*/

use limpiador_core::Result;
use notify::{Event, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::mpsc::Receiver;

pub struct FileWatcher {
    watcher: notify::RecommendedWatcher,
}

impl FileWatcher {
    pub fn new() -> Result<(Self, Receiver<notify::Result<Event>>)> {
        let (tx, rx) = std::sync::mpsc::channel();

        let watcher = notify::recommended_watcher(move |res| {
            let _ = tx.send(res);
        })?;

        Ok((Self { watcher }, rx))
    }

    pub fn watch(&mut self, path: &Path) -> Result<()> {
        self.watcher.watch(path, RecursiveMode::Recursive)?;
        Ok(())
    }

    pub fn unwatch(&mut self, path: &Path) -> Result<()> {
        self.watcher.unwatch(path)?;
        Ok(())
    }
}
