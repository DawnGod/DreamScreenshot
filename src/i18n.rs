//! Interface language: English or Simplified Chinese. Each string sits next to
//! the code that shows it, as `tr("English", "中文")`, so none can go missing.

use std::sync::atomic::{AtomicBool, Ordering};

static CHINESE: AtomicBool = AtomicBool::new(false);

pub fn tr(english: &'static str, chinese: &'static str) -> &'static str {
    if is_chinese() { chinese } else { english }
}

pub fn is_chinese() -> bool {
    CHINESE.load(Ordering::Relaxed)
}

pub fn set_chinese(on: bool) {
    CHINESE.store(on, Ordering::Relaxed);
}

/// The saved choice wins; otherwise follow the system language.
pub fn init(saved: Option<&str>) {
    let tag = saved.map(str::to_string).or_else(sys_locale::get_locale);
    set_chinese(tag.is_some_and(|tag| prefers_simplified(&tag)));
}

fn prefers_simplified(tag: &str) -> bool {
    let tag = tag.to_ascii_lowercase().replace('_', "-");
    let mut parts = tag.split(['-', '.', '@']);
    parts.next() == Some("zh")
        && (tag.contains("hans") || !parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_simplified_chinese_locales() {
        for tag in ["zh", "zh-CN", "zh_CN.UTF-8", "zh-Hans-HK", "zh-SG"] {
            assert!(prefers_simplified(tag), "{tag}");
        }
        for tag in ["en-US", "ja-JP", "zh-TW", "zh-Hant", "zh_HK.UTF-8"] {
            assert!(!prefers_simplified(tag), "{tag}");
        }
    }
}
