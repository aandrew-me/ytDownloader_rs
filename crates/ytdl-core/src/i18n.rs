//! Localization support with 23 embedded translation dictionaries from `translations/*.json`.

use std::collections::HashMap;

pub struct LocaleEntry {
    pub code: &'static str,
    pub label: &'static str,
    pub json: &'static str,
}

pub const AVAILABLE_LOCALES: &[LocaleEntry] = &[
    LocaleEntry { code: "en", label: "English", json: include_str!("../translations/en.json") },
    LocaleEntry { code: "ar-SA", label: "العربية (ar-SA)", json: include_str!("../translations/ar-SA.json") },
    LocaleEntry { code: "bn-BD", label: "বাংলা (bn-BD)", json: include_str!("../translations/bn-BD.json") },
    LocaleEntry { code: "de-DE", label: "Deutsch (de-DE)", json: include_str!("../translations/de-DE.json") },
    LocaleEntry { code: "el-GR", label: "Ελληνικά (el-GR)", json: include_str!("../translations/el-GR.json") },
    LocaleEntry { code: "es-ES", label: "Español (es-ES)", json: include_str!("../translations/es-ES.json") },
    LocaleEntry { code: "eu-ES", label: "Euskara (eu-ES)", json: include_str!("../translations/eu-ES.json") },
    LocaleEntry { code: "fa-IR", label: "فارسی (fa-IR)", json: include_str!("../translations/fa-IR.json") },
    LocaleEntry { code: "fi-FI", label: "Suomi (fi-FI)", json: include_str!("../translations/fi-FI.json") },
    LocaleEntry { code: "fr-FR", label: "Français (fr-FR)", json: include_str!("../translations/fr-FR.json") },
    LocaleEntry { code: "hi-IN", label: "हिन्दी (hi-IN)", json: include_str!("../translations/hi-IN.json") },
    LocaleEntry { code: "hu-HU", label: "Magyar (hu-HU)", json: include_str!("../translations/hu-HU.json") },
    LocaleEntry { code: "it-IT", label: "Italiano (it-IT)", json: include_str!("../translations/it-IT.json") },
    LocaleEntry { code: "ja-JP", label: "日本語 (ja-JP)", json: include_str!("../translations/ja-JP.json") },
    LocaleEntry { code: "ne-NP", label: "नेपाली (ne-NP)", json: include_str!("../translations/ne-NP.json") },
    LocaleEntry { code: "pl-PL", label: "Polski (pl-PL)", json: include_str!("../translations/pl-PL.json") },
    LocaleEntry { code: "pt-BR", label: "Português (pt-BR)", json: include_str!("../translations/pt-BR.json") },
    LocaleEntry { code: "ru-RU", label: "Русский (ru-RU)", json: include_str!("../translations/ru-RU.json") },
    LocaleEntry { code: "tr-TR", label: "Türkçe (tr-TR)", json: include_str!("../translations/tr-TR.json") },
    LocaleEntry { code: "uk-UA", label: "Українська (uk-UA)", json: include_str!("../translations/uk-UA.json") },
    LocaleEntry { code: "vi-VN", label: "Tiếng Việt (vi-VN)", json: include_str!("../translations/vi-VN.json") },
    LocaleEntry { code: "zh-CN", label: "简体中文 (zh-CN)", json: include_str!("../translations/zh-CN.json") },
    LocaleEntry { code: "zh-TW", label: "繁體中文 (zh-TW)", json: include_str!("../translations/zh-TW.json") },
];

/// Returns `true` if `locale` uses a right-to-left script (`ar-SA`, `fa-IR`, etc.).
pub fn is_rtl_locale(locale: &str) -> bool {
    let base = locale
        .trim()
        .split(['-', '_', '.'])
        .next()
        .unwrap_or("");
    matches!(
        base.to_ascii_lowercase().as_str(),
        "ar" | "ckb" | "dv" | "fa" | "he" | "iw" | "ks" | "ps" | "sd" | "ug" | "ur" | "yi"
    )
}

/// Normalizes a locale tag matching `normalizeLocale` in `translations/i18n.js`.
pub fn normalize_locale(locale: &str) -> String {
    let trimmed = locale.trim().split('.').next().unwrap_or("").trim();
    if trimmed.is_empty() {
        return "en".to_string();
    }
    let mut parts = trimmed.split(['-', '_']);
    let lang = parts.next().unwrap_or("en").to_ascii_lowercase();
    let region = parts.next().filter(|r| !r.is_empty()).map(str::to_ascii_uppercase);

    if region.is_none() {
        let default_region = match lang.as_str() {
            "zh" => Some("CN"),
            "en" => Some("US"),
            "ru" => Some("RU"),
            "pt" => Some("BR"),
            "fi" => Some("FI"),
            "fr" => Some("FR"),
            "es" => Some("ES"),
            "de" => Some("DE"),
            "it" => Some("IT"),
            "ja" => Some("JP"),
            "ar" => Some("SA"),
            _ => None,
        };
        if let Some(r) = default_region {
            return format!("{lang}-{r}");
        }
    }

    match region {
        Some(r) => format!("{lang}-{r}"),
        None => lang,
    }
}

/// Resolves any locale tag (e.g. `"en-US"`, `"es-MX"`) to its matching `AVAILABLE_LOCALES` code.
pub fn resolve_locale_code(locale: &str) -> &'static str {
    let normalized = normalize_locale(locale);
    if normalized.eq_ignore_ascii_case("en") || normalized.eq_ignore_ascii_case("en-US") {
        return "en";
    }
    let base_lang = normalized.split('-').next().unwrap_or("");
    AVAILABLE_LOCALES
        .iter()
        .find(|entry| entry.code.eq_ignore_ascii_case(&normalized))
        .or_else(|| {
            AVAILABLE_LOCALES.iter().find(|entry| {
                entry.code.split('-').next().unwrap_or("").eq_ignore_ascii_case(base_lang)
                    && entry.code != "en"
            })
        })
        .map(|entry| entry.code)
        .unwrap_or("en")
}

#[derive(Debug, Clone)]
pub struct Translations {
    pub locale: String,
    strings: HashMap<String, String>,
}

impl Default for Translations {
    fn default() -> Self {
        Self::load("en")
    }
}

impl Translations {
    /// Loads `en.json` as fallback and overlays the matching locale dictionary.
    pub fn load(locale: &str) -> Self {
        let normalized = normalize_locale(locale);
        let en_json = AVAILABLE_LOCALES[0].json;
        let mut strings: HashMap<String, String> =
            serde_json::from_str(en_json).unwrap_or_default();

        let resolved = resolve_locale_code(&normalized);
        if resolved != "en"
            && let Some(entry) = AVAILABLE_LOCALES.iter().find(|e| e.code == resolved)
            && let Ok(overlay) = serde_json::from_str::<HashMap<String, String>>(entry.json)
        {
            strings.extend(overlay);
        }

        Self {
            locale: normalized,
            strings,
        }
    }

    /// Translates `key`, returning the key itself if not present.
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).map(String::as_str).unwrap_or(key)
    }

    /// Translates `key`, returning `fallback` when missing or equal to `key`.
    pub fn t_or<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.strings
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty() && *v != key)
            .unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_locales_like_js() {
        assert_eq!(normalize_locale(""), "en");
        assert_eq!(normalize_locale("en"), "en-US");
        assert_eq!(normalize_locale("en_US.UTF-8"), "en-US");
        assert_eq!(normalize_locale("zh"), "zh-CN");
        assert_eq!(normalize_locale("zh-tw"), "zh-TW");
        assert_eq!(normalize_locale("de"), "de-DE");
        assert_eq!(normalize_locale("uk-ua"), "uk-UA");
    }

    #[test]
    fn detects_rtl_and_resolves_locale_codes() {
        assert!(is_rtl_locale("ar-SA"));
        assert!(is_rtl_locale("fa-IR"));
        assert!(is_rtl_locale("ar"));
        assert!(!is_rtl_locale("en-US"));
        assert!(!is_rtl_locale("ru-RU"));

        assert_eq!(resolve_locale_code("en-US"), "en");
        assert_eq!(resolve_locale_code("en"), "en");
        assert_eq!(resolve_locale_code("es-MX"), "es-ES");
        assert_eq!(resolve_locale_code("zh-tw"), "zh-TW");
        assert_eq!(resolve_locale_code("xx-YY"), "en");
    }

    #[test]
    fn loads_all_23_embedded_locales_and_falls_back_to_english() {
        for entry in AVAILABLE_LOCALES {
            let tr = Translations::load(entry.code);
            assert!(!tr.strings.is_empty(), "locale {} failed to parse", entry.code);
            assert_ne!(tr.t("download"), "download", "missing 'download' key in {}", entry.code);
        }
        let en = Translations::load("en");
        assert_eq!(en.t("nonexistent_key_xyz"), "nonexistent_key_xyz");
        assert_eq!(en.t_or("nonexistent_key_xyz", "Fallback"), "Fallback");
        assert_eq!(en.t_or("download", "Fallback"), "Download");
    }
}
