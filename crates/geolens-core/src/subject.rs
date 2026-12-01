//! 学科身份：只描述“这是哪一门”，不承载任何 UI 或求解逻辑。
//!
//! 引擎注册表与顶部切换器都按这里的顺序展示，保证“几何 | 函数 | 物理 | 化学”
//! 在课程、配置与界面里始终是同一个稳定顺序。

use serde::{Deserialize, Serialize};

/// 四门基础学科。`Algebra` 在界面上显示为“函数”，更贴近初中课标。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    Geometry,
    Algebra,
    Physics,
    Chemistry,
}

impl Subject {
    /// 固定展示顺序，也是注册表的默认顺序。
    pub const ALL: [Self; 4] = [
        Self::Geometry,
        Self::Algebra,
        Self::Physics,
        Self::Chemistry,
    ];

    /// 顶部胶囊里的短标签。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Geometry => "几何",
            Self::Algebra => "函数",
            Self::Physics => "物理",
            Self::Chemistry => "化学",
        }
    }

    /// 占位画布与页面标题使用的完整名称。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Geometry => "几何",
            Self::Algebra => "函数",
            Self::Physics => "物理",
            Self::Chemistry => "化学",
        }
    }

    /// 稳定 key：以后写入配置或进度时不要依赖中文标签。
    pub const fn key(self) -> &'static str {
        match self {
            Self::Geometry => "geometry",
            Self::Algebra => "algebra",
            Self::Physics => "physics",
            Self::Chemistry => "chemistry",
        }
    }

    /// 从稳定 key 还原，供自动恢复上次学科时使用。
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "geometry" => Some(Self::Geometry),
            "algebra" => Some(Self::Algebra),
            "physics" => Some(Self::Physics),
            "chemistry" => Some(Self::Chemistry),
            _ => None,
        }
    }
}

impl Default for Subject {
    fn default() -> Self {
        Self::Geometry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 四科顺序与标签稳定() {
        let labels: Vec<_> = Subject::ALL.iter().map(|s| s.label()).collect();
        assert_eq!(labels, ["几何", "函数", "物理", "化学"]);
        assert_eq!(Subject::default(), Subject::Geometry);
    }

    #[test]
    fn 稳定_key_可以往返() {
        for subject in Subject::ALL {
            assert_eq!(Subject::from_key(subject.key()), Some(subject));
        }
        assert_eq!(Subject::from_key("unknown"), None);
    }
}
