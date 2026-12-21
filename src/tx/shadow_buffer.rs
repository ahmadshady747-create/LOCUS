//! In-Memory Staging Layer with Rollback Journal.

#![forbid(unsafe_code)]

use crate::types::{Language, TxStagedFile};
use std::collections::HashMap;

/// In-memory shadow buffer storing staged file modifications prior to disk commit.
pub struct ShadowBuffer {
    staged: HashMap<String, TxStagedFile>,
    journal: Vec<String>, // ordered list of staged file paths
}

impl Default for ShadowBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl ShadowBuffer {
    pub fn new() -> Self {
        Self {
            staged: HashMap::new(),
            journal: Vec::new(),
        }
    }

    /// Stage a file edit in memory, capturing original disk content if available.
    ///
    /// Rejects paths outside the workspace root and returns an error if an existing
    /// file cannot be read (so rollback never deletes an unreadable existing file).
    pub fn stage(
        &mut self,
        path: &str,
        staged_content: &str,
        language: Language,
    ) -> Result<(), String> {
        let resolved = crate::path_guard::resolve_write_target(path)?;

        let original_content = match std::fs::read_to_string(&resolved) {
            Ok(content) => Some(content),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(format!(
                    "Failed to read existing file '{}' before staging: {}",
                    path, e
                ));
            }
        };

        let file = TxStagedFile {
            path: path.to_string(),
            original_content,
            staged_content: staged_content.to_string(),
            language,
        };

        if !self.staged.contains_key(path) {
            self.journal.push(path.to_string());
        }
        self.staged.insert(path.to_string(), file);
        Ok(())
    }

    /// Get reference to a staged file.
    pub fn get_staged(&self, path: &str) -> Option<&TxStagedFile> {
        self.staged.get(path)
    }

    /// Get all staged files.
    pub fn all_staged(&self) -> Vec<&TxStagedFile> {
        self.journal
            .iter()
            .filter_map(|p| self.staged.get(p))
            .collect()
    }

    /// Number of staged files.
    pub fn len(&self) -> usize {
        self.staged.len()
    }

    /// Check if buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.staged.is_empty()
    }

    /// Clear all staged edits and journal.
    pub fn clear(&mut self) {
        self.staged.clear();
        self.journal.clear();
    }
}
