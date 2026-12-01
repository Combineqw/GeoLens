//! 本地轻量进度记录。
//!
//! 刻意**只记三件事**：这一关走通过没有、微变式看过没有、用过几次提示。
//! 没有连续打卡、没有断签、没有“今天还没学”的提醒——任何会诱发焦虑的字段
//! 都不允许出现在这个结构里。
//!
//! 存储是单个 JSON 文件，写入走「临时文件 + rename」的原子替换，
//! 断电/被杀进程最多丢掉最后一次写入，不会写出半个文件。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LevelRecord {
    /// 是否完整走过一遍。
    pub cleared: bool,
    /// 是否点开过微变式对比。
    pub variant_seen: bool,
    /// 用过几次提示（仅用于决定以后默认给不给更细的提示）。
    pub hints_used: u8,
    /// 柔和提示触发次数（永不上屏，只用于课程迭代时定位“哪一步最容易绕”）。
    pub gentle_tries: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    pub schema: u32,
    pub levels: BTreeMap<String, LevelRecord>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            levels: BTreeMap::new(),
        }
    }
}

pub struct ProgressStore {
    path: Option<PathBuf>,
    data: Progress,
    last_error: Option<String>,
}

impl ProgressStore {
    /// `path = None` 时退化为纯内存模式（例如安卓首启没有沙箱目录）。
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut store = Self {
            path,
            data: Progress::default(),
            last_error: None,
        };
        if let Some(p) = store.path.clone() {
            match fs::read_to_string(&p) {
                Ok(text) => match serde_json::from_str::<Progress>(&text) {
                    Ok(mut data) => {
                        if data.schema == 0 {
                            data.schema = SCHEMA;
                        }
                        store.data = data;
                    }
                    Err(e) => {
                        // 坏文件不阻塞使用：备份后从空进度开始。
                        let bak = p.with_extension("json.bak");
                        let _ = fs::rename(&p, &bak);
                        store.last_error = Some(format!("进度文件无法解析，已备份：{e}"));
                    }
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => store.last_error = Some(format!("读取进度失败：{e}")),
            }
        }
        store
    }

    pub fn data(&self) -> &Progress {
        &self.data
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn record(&self, level_id: &str) -> Option<&LevelRecord> {
        self.data.levels.get(level_id)
    }

    pub fn is_cleared(&self, level_id: &str) -> bool {
        self.data
            .levels
            .get(level_id)
            .map(|r| r.cleared)
            .unwrap_or(false)
    }

    pub fn cleared_count(&self) -> usize {
        self.data.levels.values().filter(|r| r.cleared).count()
    }

    /// 一关走完时调用一次。
    pub fn mark_cleared(&mut self, level_id: &str, hints_used: u8, gentle_tries: u16) {
        let rec = self.data.levels.entry(level_id.to_string()).or_default();
        rec.cleared = true;
        rec.hints_used = rec.hints_used.max(hints_used);
        rec.gentle_tries = rec.gentle_tries.saturating_add(gentle_tries);
    }

    pub fn mark_variant_seen(&mut self, level_id: &str) {
        let rec = self.data.levels.entry(level_id.to_string()).or_default();
        rec.variant_seen = true;
    }

    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.path = path;
    }

    /// 原子落盘。失败只记录，不弹窗、不打断学习。
    pub fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(&self.data)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let tmp = tmp_path(&path);
        fs::write(&tmp, text.as_bytes())?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// 存档位置（UI 的「本机进度」一栏会显示它，不藏起来）。
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "geolens-test-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn 存档能往返_坏文件不崩() {
        let dir = temp_dir();
        let path = dir.join("progress.json");

        let mut store = ProgressStore::load(Some(path.clone()));
        assert!(!store.is_cleared("parallel-angles"));
        store.mark_cleared("parallel-angles", 2, 1);
        store.mark_variant_seen("parallel-angles");
        store.save().unwrap();

        let reloaded = ProgressStore::load(Some(path.clone()));
        assert!(reloaded.is_cleared("parallel-angles"));
        assert_eq!(reloaded.cleared_count(), 1);
        assert!(reloaded.data().levels["parallel-angles"].variant_seen);
        assert!(reloaded.last_error().is_none());

        // 写入垃圾内容：应当备份并降级为空进度，而不是 panic
        fs::write(&path, b"{ this is not json").unwrap();
        let broken = ProgressStore::load(Some(path.clone()));
        assert!(broken.last_error().is_some());
        assert!(!broken.is_cleared("parallel-angles"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn 没有路径时是纯内存模式() {
        let mut store = ProgressStore::load(None);
        store.mark_cleared("x", 0, 0);
        assert!(store.save().is_ok());
        assert!(store.is_cleared("x"));
    }
}
