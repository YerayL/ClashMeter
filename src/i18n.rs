//! UI language. The sampling thread sends structured data and errors, never
//! translated strings. Database keys stay the same across locale changes.
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Chinese,
}

thread_local! {
    static CURRENT: Cell<Language> = const { Cell::new(Language::English) };
}

impl Language {
    pub fn current() -> Self {
        CURRENT.with(Cell::get)
    }

    pub fn apply(self) {
        CURRENT.with(|lang| lang.set(self));
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh-CN",
        }
    }

    pub fn from_code(value: Option<&str>) -> Self {
        match value {
            Some("zh-CN" | "zh" | "zh-Hans") => Self::Chinese,
            _ => Self::English,
        }
    }
}

pub fn tr(en: &'static str, zh: &'static str) -> &'static str {
    match Language::current() {
        Language::English => en,
        Language::Chinese => zh,
    }
}

#[cfg(test)]
pub fn test_language(lang: Language) -> impl Drop {
    struct Restore(Language);
    impl Drop for Restore {
        fn drop(&mut self) {
            self.0.apply();
        }
    }
    let old = Language::current();
    lang.apply();
    Restore(old)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_by_default_and_reversible() {
        assert_eq!(Language::default(), Language::English);
        assert_eq!(tr("English", "简体中文"), "English");
        {
            let _guard = test_language(Language::Chinese);
            assert_eq!(tr("English", "简体中文"), "简体中文");
        }
        assert_eq!(Language::current(), Language::English);
    }
}
