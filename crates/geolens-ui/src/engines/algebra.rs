//! 函数引擎入口。当前挂载通用占位，后续可替换为真正的函数图像引擎。

use std::path::PathBuf;

use super::placeholder::PlaceholderEngine;
use super::Subject;

pub fn build(_data_dir: Option<PathBuf>) -> PlaceholderEngine {
    PlaceholderEngine::new(Subject::Algebra)
}
