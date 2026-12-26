// Operations are serialized by the engine's existing dictionary writer.
// The IPC client selects a slot and revision, never an arbitrary path.
const BACKUP_SLOTS: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    pub slot: u8,
    pub modified_ms: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DictionaryOverview {
    pub backups: Vec<BackupEntry>,
    pub backup_failed: bool,
    pub phrases: usize,
    pub commits: u64,
    pub characters: u64,
    pub keys: u64,
    pub corrections: u64,
}

static INPUT_COUNTS: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

pub(crate) fn count_input(keys: usize, characters: usize, correction: bool) {
    for (counter, amount) in
        INPUT_COUNTS
            .iter()
            .zip([1, characters as u64, keys as u64, correction as u64])
    {
        counter.fetch_add(amount, std::sync::atomic::Ordering::Relaxed);
    }
}
fn reset_input_counts() {
    for counter in &INPUT_COUNTS {
        counter.store(0, std::sync::atomic::Ordering::Relaxed);
    }
}

impl UserDictPersistence {
    fn backup_file(&self, slot: u8) -> PathBuf {
        self.backups.join(format!("snapshot-{slot}.kxj"))
    }
    fn backup_list(&self) -> io::Result<Vec<BackupEntry>> {
        let mut entries = Vec::new();
        for slot in 0..BACKUP_SLOTS {
            let path = self.backup_file(slot);
            if !path.try_exists()? {
                continue;
            }
            let meta = std::fs::symlink_metadata(path)?;
            if !meta.is_file() {
                return Err(io::Error::other("备份路径无效"));
            }
            let modified_ms = meta
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            entries.push(BackupEntry {
                slot,
                modified_ms,
                bytes: meta.len(),
            });
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.modified_ms));
        Ok(entries)
    }
    fn save_backup(&self, lex: &UserLexicon, protected: Option<u8>) -> io::Result<()> {
        let entries = self.backup_list()?;
        let slot = (0..BACKUP_SLOTS)
            .find(|s| !entries.iter().any(|e| e.slot == *s))
            .or_else(|| {
                entries
                    .iter()
                    .rev()
                    .find(|e| Some(e.slot) != protected)
                    .map(|e| e.slot)
            })
            .ok_or_else(|| io::Error::other("无可用备份位置"))?;
        std::fs::create_dir_all(&self.backups)?;
        self.journal
            .checkpoint_copy(&self.backup_file(slot), &DictionaryWrite::Checkpoint(lex))
    }
    fn checkpoint_if_due(&self, lex: &UserLexicon) -> io::Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        if self
            .backup_list()?
            .first()
            .is_none_or(|e| now.saturating_sub(e.modified_ms) >= 86_400_000)
        {
            self.save_backup(lex, None)?;
        }
        Ok(())
    }
}
impl UserLexicon {
    fn backup_state(&self) -> io::Result<&UserDictPersistence> {
        self.persistence
            .as_ref()
            .ok_or_else(|| io::Error::other("词库暂不可用"))
    }
    fn overview(&self) -> io::Result<DictionaryOverview> {
        let state = self.backup_state()?;
        let [commits, characters, keys, corrections] = INPUT_COUNTS
            .each_ref()
            .map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
        Ok(DictionaryOverview {
            backups: state.backup_list()?,
            backup_failed: state.backup_failed,
            phrases: self.phrase_stats.len(),
            commits,
            characters,
            keys,
            corrections,
        })
    }
}
pub fn dictionary_overview() -> io::Result<DictionaryOverview> {
    request(DictionaryRequest::Overview)
}
pub fn backup_dictionary() -> io::Result<DictionaryOverview> {
    request(DictionaryRequest::Backup)
}
pub fn restore_dictionary(entry: BackupEntry) -> io::Result<DictionaryOverview> {
    request(DictionaryRequest::Restore(entry))
}
pub fn clear_input_counts() -> io::Result<DictionaryOverview> {
    request(DictionaryRequest::ResetCounters)
}

#[cfg(test)]
mod backup_tests {
    use super::*;
    #[test]
    fn backup_requests_are_read_only_except_restore() {
        let stale = BackupEntry {
            slot: 255,
            modified_ms: 0,
            bytes: 0,
        };
        assert!(UserLexicon::default()
            .manage(DictionaryRequest::Restore(stale))
            .is_err());
        #[cfg(windows)]
        assert!(!DictionaryRequest::Backup.changes_data());
    }

    #[cfg(windows)]
    #[test]
    fn encrypted_rotation_restore_and_clear() {
        let root = std::env::temp_dir().join(format!(
            "kx-rotation-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let mut lex = UserLexicon::open_journal(&root.join("test.kxj")).unwrap();
        lex.learn("shuru", "输入").unwrap();
        lex.flush_pending().unwrap();
        let first = lex.overview().unwrap().backups[0].clone();
        lex.learn("ciyu", "词语").unwrap();
        lex.manage(DictionaryRequest::Restore(first)).unwrap();
        assert!(lex.lookup_input("ciyu").is_none());
        assert!(lex.lookup_input("shuru").is_some());
        for _ in 0..4 {
            lex.manage(DictionaryRequest::Backup).unwrap();
        }
        assert_eq!(lex.overview().unwrap().backups.len(), 3);
        lex.manage(DictionaryRequest::Clear).unwrap();
        assert!(lex.overview().unwrap().backups.is_empty());
        drop(lex);
        std::fs::remove_dir_all(root).unwrap();
    }
}
