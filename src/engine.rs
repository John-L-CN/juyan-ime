//! 输入引擎抽象：`ImeEngine` trait + 轻量离线词库，并预留 librime 接入点。
//!
//! 组装顺序即优先级：[`ChainedEngine::new`] 里越靠前的引擎越先出候选，去重后截断。
//! librime 只需实现 [`ImeEngine`] 并插到链首即可（例如 `[rime, offline]`），
//! 不需要改动状态机与渲染层——这就是「预留接入点」的全部含义。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::config::EngineConfig;

/// 输入引擎接口。
pub trait ImeEngine: Send + Sync {
    /// 依据 ASCII 缓冲（拼音音节 / 英文串）给出候选，最多 `limit` 条。
    fn query(&self, buffer: &str, limit: usize) -> Vec<String>;
    fn name(&self) -> &'static str;
}

/// 内置离线词库（`data/lexicon.tsv`：`音节<TAB>候选 候选 ...`）。
pub struct OfflineLexicon {
    entries: Vec<(String, Vec<String>)>,
}

impl OfflineLexicon {
    /// 编译期内嵌的默认词库，保证掌机无外部文件也能出候选。
    pub fn embedded() -> Self {
        Self::parse(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/lexicon.tsv"
        )))
    }

    pub fn parse(text: &str) -> Self {
        let mut entries: Vec<(String, Vec<String>)> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.splitn(2, '\t');
            let key = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            let words: Vec<String> = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(|w| w.to_string())
                .collect();
            if words.is_empty() {
                continue;
            }
            match entries.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => {
                    for w in words {
                        if !v.contains(&w) {
                            v.push(w);
                        }
                    }
                }
                None => entries.push((key, words)),
            }
        }
        OfflineLexicon { entries }
    }

    /// 内嵌词库 + 外部词库（外部词库优先命中）。
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let mut engine = Self::embedded();
        if let Some(path) = path {
            if path.exists() {
                let text = fs::read_to_string(path)
                    .with_context(|| format!("读取词库失败: {}", path.display()))?;
                let extra = Self::parse(&text);
                // 外部词库置前，覆盖内嵌
                let mut merged = extra.entries;
                for (k, v) in engine.entries.into_iter() {
                    match merged.iter_mut().find(|(mk, _)| *mk == k) {
                        Some((_, mv)) => {
                            for w in v {
                                if !mv.contains(&w) {
                                    mv.push(w);
                                }
                            }
                        }
                        None => merged.push((k, v)),
                    }
                }
                engine.entries = merged;
            }
        }
        Ok(engine)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl ImeEngine for OfflineLexicon {
    fn query(&self, buffer: &str, limit: usize) -> Vec<String> {
        let buf = buffer.trim().to_ascii_lowercase();
        if buf.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        // 1) 精确音节
        if let Some((_, words)) = self.entries.iter().find(|(k, _)| *k == buf) {
            out.extend(words.iter().cloned());
        }
        // 2) 前缀（声母态如 "sh" → 汇总 shi/sha/shou… 的高频字）
        for (k, words) in self.entries.iter() {
            if k != &buf && k.starts_with(&buf) {
                for w in words {
                    out.push(w.clone());
                    if out.len() >= limit {
                        break;
                    }
                }
            }
            if out.len() >= limit {
                break;
            }
        }
        let mut deduped: Vec<String> = Vec::new();
        for w in out {
            if !deduped.contains(&w) {
                deduped.push(w);
            }
            if deduped.len() >= limit {
                break;
            }
        }
        deduped
    }

    fn name(&self) -> &'static str {
        "offline"
    }
}

/// 多引擎链（librime 接入点：把 rime 放到链首）。
pub struct ChainedEngine {
    engines: Vec<Box<dyn ImeEngine>>,
}

impl ChainedEngine {
    pub fn new(engines: Vec<Box<dyn ImeEngine>>) -> Self {
        ChainedEngine { engines }
    }

    /// 预留：`librime` / `rime-sys` 适配器插到链首。
    pub fn with_rime(mut self, rime: Box<dyn ImeEngine>) -> Self {
        self.engines.insert(0, rime);
        self
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.engines.iter().map(|e| e.name()).collect()
    }
}

impl ImeEngine for ChainedEngine {
    fn query(&self, buffer: &str, limit: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for engine in &self.engines {
            for w in engine.query(buffer, limit) {
                if !out.contains(&w) {
                    out.push(w);
                }
                if out.len() >= limit {
                    return out;
                }
            }
        }
        out
    }

    fn name(&self) -> &'static str {
        "chain"
    }
}

/// 依据配置组装引擎。
pub fn build(cfg: &EngineConfig) -> Result<Box<dyn ImeEngine>> {
    let path = cfg.lexicon.as_deref().map(Path::new);
    let lexicon = OfflineLexicon::load(path)?;
    // `cfg.rime == true` 时，此处应 `with_rime(...)`；当前构建未链接 librime，
    // 因此运行期自动降级为纯离线词库（不阻断输入）。
    let chain = ChainedEngine::new(vec![Box::new(lexicon)]);
    Ok(Box::new(chain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_lexicon_is_not_empty() {
        let e = OfflineLexicon::embedded();
        assert!(e.len() > 50, "内嵌词库条目 {} 偏少", e.len());
    }

    #[test]
    fn sh_prefix_matches_shi_like_the_reference_ui() {
        let e = OfflineLexicon::embedded();
        let got = e.query("sh", 5);
        assert_eq!(got.first().map(|s| s.as_str()), Some("是"));
        assert!(got.contains(&"时".to_string()));
        assert!(got.contains(&"师".to_string()));
    }

    #[test]
    fn exact_syllable_has_priority_and_dedup() {
        let e = OfflineLexicon::parse("shi\t是 时\nsh\t事\n");
        let got = e.query("shi", 5);
        assert_eq!(got[0], "是");
        assert_eq!(got[1], "时");
        // 前缀匹配方向是“键以缓冲为前缀”，"sh" 不会因缓冲 "shi" 被带出
        assert!(!got.contains(&"事".to_string()));
        assert_eq!(got.len(), 2);
        // 去重
        let mut sorted = got.clone();
        sorted.dedup();
        assert_eq!(sorted.len(), got.len());
    }

    #[test]
    fn limit_is_respected_and_empty_buffer_is_safe() {
        let e = OfflineLexicon::embedded();
        assert!(e.query("", 5).is_empty());
        assert!(e.query("shi", 3).len() <= 3);
        assert_eq!(e.query("zzzz", 5).len(), 0);
    }

    #[test]
    fn chain_prefers_first_engine() {
        struct Const;
        impl ImeEngine for Const {
            fn query(&self, _b: &str, limit: usize) -> Vec<String> {
                vec!["RIME".into()].into_iter().take(limit).collect()
            }
            fn name(&self) -> &'static str {
                "const"
            }
        }
        let chain = ChainedEngine::new(vec![Box::new(OfflineLexicon::embedded())])
            .with_rime(Box::new(Const));
        let got = chain.query("shi", 3);
        assert_eq!(got[0], "RIME");
        assert!(got.len() <= 3);
        assert_eq!(chain.names()[0], "const");
    }

    #[test]
    fn external_lexicon_overrides_embedded() {
        let dir = std::env::temp_dir().join("juyan-ime-test-lexicon");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("extra.tsv");
        std::fs::write(&p, "shi\t甲 乙\n").unwrap();
        let e = OfflineLexicon::load(Some(&p)).unwrap();
        let got = e.query("shi", 4);
        assert_eq!(got[0], "甲");
        assert!(got.contains(&"是".to_string()));
    }
}
