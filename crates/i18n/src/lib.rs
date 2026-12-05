//! Mindoms localization.
//!
//! Messages are Fluent (`.ftl`) files under `locales/<tag>/`, embedded at build time.
//! Locale tags are parsed with ICU4X. Simplified Chinese (`zh-CN`) and English (`en-US`) are
//! first-class locales; every message must exist in both.

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use icu_locale_core::Locale;
use unic_langid::LanguageIdentifier;

/// A locale Mindoms ships messages for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportedLocale {
    ZhCn,
    EnUs,
}

impl SupportedLocale {
    /// All shipped locales.
    pub const ALL: [SupportedLocale; 2] = [SupportedLocale::ZhCn, SupportedLocale::EnUs];

    /// Locale used when nothing better matches.
    pub const FALLBACK: SupportedLocale = SupportedLocale::EnUs;

    /// BCP 47 tag of the locale.
    pub const fn tag(self) -> &'static str {
        match self {
            SupportedLocale::ZhCn => "zh-CN",
            SupportedLocale::EnUs => "en-US",
        }
    }

    fn source(self) -> &'static str {
        match self {
            SupportedLocale::ZhCn => include_str!("../locales/zh-CN/main.ftl"),
            SupportedLocale::EnUs => include_str!("../locales/en-US/main.ftl"),
        }
    }

    /// Pick the best shipped locale for a BCP 47 tag such as `zh-Hans-CN` or `en-GB`.
    ///
    /// Any Chinese tag that is not explicitly Traditional maps to `zh-CN`; everything else
    /// falls back to `en-US` for now.
    pub fn negotiate(tag: &str) -> SupportedLocale {
        let Ok(locale) = Locale::try_from_str(tag) else {
            return Self::FALLBACK;
        };
        let id = &locale.id;
        if id.language.as_str() == "zh" {
            let traditional = id.script.is_some_and(|s| s.as_str() == "Hant");
            if !traditional {
                return SupportedLocale::ZhCn;
            }
        }
        Self::FALLBACK
    }
}

/// Error raised while building a localizer.
#[derive(Debug)]
pub struct I18nError(String);

impl std::fmt::Display for I18nError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for I18nError {}

/// Formats messages for one locale.
pub struct Localizer {
    locale: SupportedLocale,
    bundle: FluentBundle<FluentResource>,
}

impl Localizer {
    /// Build a localizer for `locale` from the embedded Fluent messages.
    pub fn new(locale: SupportedLocale) -> Result<Self, I18nError> {
        let langid: LanguageIdentifier = locale
            .tag()
            .parse()
            .map_err(|e| I18nError(format!("invalid locale tag {}: {e}", locale.tag())))?;
        let resource = FluentResource::try_new(locale.source().to_owned())
            .map_err(|(_, errs)| I18nError(format!("{}: {errs:?}", locale.tag())))?;
        let mut bundle = FluentBundle::new(vec![langid]);
        // Keep output free of Unicode isolation marks; the shell UI handles direction itself.
        bundle.set_use_isolating(false);
        bundle
            .add_resource(resource)
            .map_err(|errs| I18nError(format!("{}: {errs:?}", locale.tag())))?;
        Ok(Self { locale, bundle })
    }

    /// The locale this localizer formats for.
    pub fn locale(&self) -> SupportedLocale {
        self.locale
    }

    /// Whether the message `id` exists.
    pub fn has_message(&self, id: &str) -> bool {
        self.bundle.has_message(id)
    }

    /// Format message `id`. Returns the id itself when the message is missing.
    pub fn format(&self, id: &str, args: Option<&FluentArgs<'_>>) -> String {
        let Some(pattern) = self.bundle.get_message(id).and_then(|m| m.value()) else {
            return id.to_owned();
        };
        let mut errors = Vec::new();
        self.bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message_ids(source: &str) -> Vec<String> {
        let mut ids: Vec<String> = source
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with(' ') && l.contains('='))
            .filter_map(|l| l.split('=').next())
            .map(|id| id.trim().to_owned())
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn all_locales_load() {
        for locale in SupportedLocale::ALL {
            let l10n = Localizer::new(locale).expect("locale loads");
            assert_eq!(l10n.format("app-name", None), "Mindoms");
        }
    }

    #[test]
    fn locales_have_same_message_ids() {
        let reference = message_ids(SupportedLocale::FALLBACK.source());
        for locale in SupportedLocale::ALL {
            assert_eq!(message_ids(locale.source()), reference, "{}", locale.tag());
        }
    }

    #[test]
    fn formats_arguments_in_chinese() {
        let l10n = Localizer::new(SupportedLocale::ZhCn).unwrap();
        let mut args = FluentArgs::new();
        args.set("component", "程序坞");
        assert_eq!(
            l10n.format("shell-starting", Some(&args)),
            "正在启动 程序坞"
        );
    }

    #[test]
    fn negotiates_locales() {
        assert_eq!(SupportedLocale::negotiate("zh-CN"), SupportedLocale::ZhCn);
        assert_eq!(
            SupportedLocale::negotiate("zh-Hans-SG"),
            SupportedLocale::ZhCn
        );
        assert_eq!(
            SupportedLocale::negotiate("zh-Hant-TW"),
            SupportedLocale::EnUs
        );
        assert_eq!(SupportedLocale::negotiate("en-GB"), SupportedLocale::EnUs);
        assert_eq!(
            SupportedLocale::negotiate("not a tag"),
            SupportedLocale::EnUs
        );
    }
}
