//! Interface language for the messages the backend produces (check results, validation errors, tray menu…).
//!
//! The page has its own dictionary (ui/i18n.js); this module is for the Rust side. The current language is a
//! process-wide setting, switched when the settings are loaded or saved, so message-producing functions do not
//! need a language parameter. Tests that want a specific language use [`with_lang`], which overrides it for
//! the calling thread only, so parallel tests do not disturb each other.
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    ZhTw,
    En,
}

impl Lang {
    /// The tag used in settings and by the page: `zh-TW` or `en`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::ZhTw => "zh-TW",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code {
            "zh-TW" => Some(Lang::ZhTw),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

/// What the `language` setting means: `auto` follows Windows' display language, anything else is taken as
/// given. An unknown value falls back to automatic rather than failing.
pub fn resolve(setting: &str, system: Lang) -> Lang {
    Lang::from_code(setting).unwrap_or(system)
}

/// The setting values the UI offers.
pub fn is_valid_setting(setting: &str) -> bool {
    setting == "auto" || Lang::from_code(setting).is_some()
}

/// Windows language id (LANGID) to our two languages: every Chinese variant gets Traditional Chinese (a
/// Simplified Chinese reader copes with it better than with English), everything else gets English.
pub fn lang_from_langid(langid: u16) -> Lang {
    const LANG_CHINESE: u16 = 0x04;
    if langid & 0x3ff == LANG_CHINESE {
        Lang::ZhTw
    } else {
        Lang::En
    }
}

/// Windows' display language, or English when it cannot be read.
pub fn system_lang() -> Lang {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    lang_from_langid(unsafe { GetUserDefaultUILanguage() })
}

// 0 = Traditional Chinese (the default, which is also what the unit tests assume), 1 = English.
static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub fn set_current(lang: Lang) {
    CURRENT.store(if lang == Lang::En { 1 } else { 0 }, Ordering::Relaxed);
}

pub fn current() -> Lang {
    if let Some(l) = OVERRIDE.with(|o| o.get()) {
        return l;
    }
    if CURRENT.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::ZhTw
    }
}

/// The text in the current language. Both versions are built by the caller, so use `&format!(..)` for
/// messages with values.
pub fn pick(zh: &str, en: &str) -> String {
    match current() {
        Lang::En => en.to_string(),
        Lang::ZhTw => zh.to_string(),
    }
}

/// Runs `f` with `lang` as the current language for this thread only (for tests).
pub fn with_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    let previous = OVERRIDE.with(|o| o.replace(Some(lang)));
    let out = f();
    OVERRIDE.with(|o| o.set(previous));
    out
}

/// True when the text contains a CJK ideograph or CJK punctuation; for tests that assert an English message
/// has no leftover Chinese.
pub fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{3000}'..='\u{303f}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_setting_wins_and_auto_follows_the_system() {
        assert_eq!(resolve("en", Lang::ZhTw), Lang::En);
        assert_eq!(resolve("zh-TW", Lang::En), Lang::ZhTw);
        assert_eq!(resolve("auto", Lang::En), Lang::En);
        assert_eq!(resolve("auto", Lang::ZhTw), Lang::ZhTw);
        assert_eq!(resolve("klingon", Lang::En), Lang::En);
    }

    #[test]
    fn every_chinese_langid_gets_traditional_chinese_the_rest_english() {
        assert_eq!(lang_from_langid(0x0404), Lang::ZhTw); // zh-TW
        assert_eq!(lang_from_langid(0x0804), Lang::ZhTw); // zh-CN
        assert_eq!(lang_from_langid(0x0c04), Lang::ZhTw); // zh-HK
        assert_eq!(lang_from_langid(0x0409), Lang::En); // en-US
        assert_eq!(lang_from_langid(0x0411), Lang::En); // ja-JP
    }

    #[test]
    fn only_the_three_setting_values_are_valid() {
        for ok in ["auto", "zh-TW", "en"] {
            assert!(is_valid_setting(ok), "{ok}");
        }
        for bad in ["", "zh", "EN", "english", "zh-CN"] {
            assert!(!is_valid_setting(bad), "{bad}");
        }
    }

    #[test]
    fn pick_follows_the_thread_override_and_restores_it() {
        assert_eq!(pick("中", "en"), "中");
        with_lang(Lang::En, || {
            assert_eq!(pick("中", "en"), "en");
            with_lang(Lang::ZhTw, || assert_eq!(pick("中", "en"), "中"));
            assert_eq!(pick("中", "en"), "en");
        });
        assert_eq!(pick("中", "en"), "中");
    }

    #[test]
    fn has_cjk_sees_ideographs_and_fullwidth_punctuation() {
        assert!(has_cjk("找不到"));
        assert!(has_cjk("ok，"));
        assert!(!has_cjk("Cannot find basalt.exe (C:/x)"));
    }

    #[test]
    fn the_system_language_can_be_read() {
        // Whatever the machine uses, it is one of the two.
        assert!(matches!(system_lang(), Lang::ZhTw | Lang::En));
    }
}
