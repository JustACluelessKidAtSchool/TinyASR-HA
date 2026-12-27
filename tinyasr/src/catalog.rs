//! Catalog of Telegram TinyASR quantized INT4 model packs and BCP-47 language resolution.

/// Base URL for pre-quantized TinyASR runtime models on Hugging Face.
pub const HF_MODELS_BASE_URL: &str =
    "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/";
/// Uncompressed filename of Silero VAD stored in the local cache.
pub const SILERO_VAD_FILE: &str = "silero_vad.onnx";
/// Uncompressed filename of `tinylid` spoken language identifier.
pub const TINYLID_FILE: &str = "tinylid.bin";
/// Uncompressed filename of `tinypar` paragraph formatting model.
pub const TINYPAR_FILE: &str = "tinypar.tpar";

/// Metadata for a single `.tzf` model pack hosted in `TelegramMessenger/TinyASR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelPack {
    /// Pack identifier (stem of `<id>.tzf.gz` on Hugging Face).
    pub id: &'static str,
    /// Human-readable description shown in logs and Wyoming metadata.
    pub description: &'static str,
    /// Language/variant codes present inside this model pack.
    pub langs: &'static [&'static str],
    /// Approximate download size in MiB (gzipped).
    pub size_mib: u16,
}

impl ModelPack {
    /// Uncompressed local cache filename (e.g. `en-ru-uk.tzf`).
    #[must_use]
    pub fn filename(&self) -> String {
        format!("{}.tzf", self.id)
    }
}

/// Complete catalog of the 38 quantized INT4 `.tzf.gz` packs in `TelegramMessenger/TinyASR/models/`.
pub const MODEL_PACKS: &[ModelPack] = &[
    ModelPack {
        id: "en-ru-uk",
        description: "English, Russian, Ukrainian",
        langs: &["en", "ru", "uk"],
        size_mib: 33,
    },
    ModelPack {
        id: "en-es-it-pt",
        description: "Spanish, Italian, Portuguese",
        langs: &["es", "it", "pt"],
        size_mib: 32,
    },
    ModelPack {
        id: "fr-de",
        description: "French, German",
        langs: &["fr", "de"],
        size_mib: 32,
    },
    ModelPack {
        id: "nl-sv-no-da-is-af",
        description: "Dutch, Swedish, Norwegian, Danish, Icelandic, Afrikaans",
        langs: &["nl", "sv", "no-Bokmål", "no-Nynorsk", "da", "is", "af"],
        size_mib: 37,
    },
    ModelPack {
        id: "pl-cs-sk",
        description: "Polish, Czech, Slovak",
        langs: &["pl", "cs", "sk"],
        size_mib: 32,
    },
    ModelPack {
        id: "bg-sr-hr-bs-sl-mk",
        description: "Bulgarian, Serbian, Croatian, Bosnian, Slovenian, Macedonian",
        langs: &["bg", "sr", "sr-Latn", "hr", "bs", "sl", "mk"],
        size_mib: 36,
    },
    ModelPack {
        id: "ro-sq",
        description: "Romanian, Albanian",
        langs: &["ro", "sq"],
        size_mib: 35,
    },
    ModelPack {
        id: "hu-fi-et",
        description: "Hungarian, Finnish, Estonian",
        langs: &["hu", "fi", "et"],
        size_mib: 36,
    },
    ModelPack {
        id: "lt-lv",
        description: "Lithuanian, Latvian",
        langs: &["lt", "lv"],
        size_mib: 35,
    },
    ModelPack {
        id: "el",
        description: "Greek",
        langs: &["el"],
        size_mib: 34,
    },
    ModelPack {
        id: "be",
        description: "Belarusian",
        langs: &["be"],
        size_mib: 35,
    },
    ModelPack {
        id: "tr-az",
        description: "Turkish, Azerbaijani",
        langs: &["tr", "az"],
        size_mib: 31,
    },
    ModelPack {
        id: "ar",
        description: "Arabic (standard and 11 dialects)",
        langs: &[
            "ar",
            "ar-EG",
            "ar-Levantine",
            "ar-Gulf",
            "ar-IQ",
            "ar-MA",
            "ar-DZ",
            "ar-TN",
            "ar-LY",
            "ar-SD",
            "ar-YE",
            "ar-MR",
        ],
        size_mib: 31,
    },
    ModelPack {
        id: "fa",
        description: "Persian",
        langs: &["fa"],
        size_mib: 36,
    },
    ModelPack {
        id: "he",
        description: "Hebrew",
        langs: &["he"],
        size_mib: 36,
    },
    ModelPack {
        id: "hi-mr-ur",
        description: "Hindi, Marathi, Urdu",
        langs: &["hi", "hi-Deva", "mr", "mr-Deva", "ur"],
        size_mib: 32,
    },
    ModelPack {
        id: "gu-bn-pa-si-or-as",
        description: "Gujarati, Bengali, Punjabi, Sinhala, Odia, Assamese",
        langs: &["gu", "bn", "pa", "si", "or", "as"],
        size_mib: 37,
    },
    ModelPack {
        id: "bn",
        description: "Bengali",
        langs: &["bn"],
        size_mib: 34,
    },
    ModelPack {
        id: "ta-te-kn-ml",
        description: "Tamil, Telugu, Kannada, Malayalam",
        langs: &["ta", "te", "kn", "ml"],
        size_mib: 37,
    },
    ModelPack {
        id: "zh",
        description: "Chinese (Simplified, Traditional)",
        langs: &["zh-Hans", "zh-Hant"],
        size_mib: 37,
    },
    ModelPack {
        id: "yue",
        description: "Cantonese",
        langs: &["yue"],
        size_mib: 38,
    },
    ModelPack {
        id: "ja",
        description: "Japanese (Standard, Hiragana, Katakana)",
        langs: &["ja", "ja-Hira", "ja-Kana"],
        size_mib: 37,
    },
    ModelPack {
        id: "ko",
        description: "Korean",
        langs: &["ko"],
        size_mib: 36,
    },
    ModelPack {
        id: "vi",
        description: "Vietnamese",
        langs: &["vi"],
        size_mib: 35,
    },
    ModelPack {
        id: "th-lo",
        description: "Thai, Lao",
        langs: &["th", "lo"],
        size_mib: 35,
    },
    ModelPack {
        id: "id-ms",
        description: "Indonesian, Malay",
        langs: &["id", "ms"],
        size_mib: 31,
    },
    ModelPack {
        id: "my",
        description: "Burmese",
        langs: &["my"],
        size_mib: 34,
    },
    ModelPack {
        id: "en-km",
        description: "Khmer",
        langs: &["km"],
        size_mib: 30,
    },
    ModelPack {
        id: "uz",
        description: "Uzbek",
        langs: &["uz-Latn", "uz-Latin-Russian", "uz-Cyrl"],
        size_mib: 34,
    },
    ModelPack {
        id: "kk-ky",
        description: "Kazakh, Kyrgyz",
        langs: &["kk", "ky"],
        size_mib: 36,
    },
    ModelPack {
        id: "ku",
        description: "Kurdish (Kurmanji, Sorani)",
        langs: &["ku-Kurmanji", "ku-Sorani"],
        size_mib: 35,
    },
    ModelPack {
        id: "ka-hy",
        description: "Georgian, Armenian",
        langs: &["ka", "hy"],
        size_mib: 35,
    },
    ModelPack {
        id: "tt-ba",
        description: "Tatar, Bashkir",
        langs: &["tt", "ba"],
        size_mib: 36,
    },
    ModelPack {
        id: "mn",
        description: "Mongolian",
        langs: &["mn"],
        size_mib: 35,
    },
    ModelPack {
        id: "tg",
        description: "Tajik",
        langs: &["tg"],
        size_mib: 35,
    },
    ModelPack {
        id: "tk",
        description: "Turkmen",
        langs: &["tk"],
        size_mib: 35,
    },
    ModelPack {
        id: "am",
        description: "Amharic",
        langs: &["am"],
        size_mib: 35,
    },
    ModelPack {
        id: "en-fa",
        description: "English, Persian",
        langs: &["en", "fa"],
        size_mib: 32,
    },
];

/// Look up a pack by its identifier (case-insensitive, optional `.tzf` / `.tzf.gz` suffix).
#[must_use]
pub fn find_pack(id: &str) -> Option<&'static ModelPack> {
    let trimmed = id.trim();
    let stem = trimmed
        .strip_suffix(".tzf.gz")
        .or_else(|| trimmed.strip_suffix(".tzf"))
        .unwrap_or(trimmed);
    MODEL_PACKS.iter().find(|p| p.id.eq_ignore_ascii_case(stem))
}

/// Resolve the primary model pack for a requested BCP-47 / ISO language tag.
#[must_use]
pub fn resolve_pack_for_language(lang: &str) -> Option<&'static ModelPack> {
    let normalized = lang.trim().replace('_', "-").to_lowercase();
    if normalized.is_empty() || normalized == "auto" {
        return None;
    }

    let base = normalized.split('-').next().unwrap_or("");
    let pack_id = match base {
        // Prioritize dedicated single-language packs over shared multilingual packs.
        "bn" => "bn",
        "fa" => "fa",
        "en" | "ru" | "uk" => "en-ru-uk",
        "es" | "it" | "pt" => "en-es-it-pt",
        "fr" | "de" => "fr-de",
        "nl" | "sv" | "no" | "nb" | "nn" | "da" | "is" | "af" => "nl-sv-no-da-is-af",
        "pl" | "cs" | "sk" => "pl-cs-sk",
        "bg" | "sr" | "hr" | "bs" | "sl" | "mk" => "bg-sr-hr-bs-sl-mk",
        "ro" | "sq" => "ro-sq",
        "hu" | "fi" | "et" => "hu-fi-et",
        "lt" | "lv" => "lt-lv",
        "el" => "el",
        "be" => "be",
        "tr" | "az" => "tr-az",
        "ar" => "ar",
        "he" => "he",
        "hi" | "mr" | "ur" => "hi-mr-ur",
        "gu" | "pa" | "si" | "or" | "as" => "gu-bn-pa-si-or-as",
        "ta" | "te" | "kn" | "ml" => "ta-te-kn-ml",
        "zh" => "zh",
        "yue" => "yue",
        "ja" => "ja",
        "ko" => "ko",
        "vi" => "vi",
        "th" | "lo" => "th-lo",
        "id" | "ms" => "id-ms",
        "my" => "my",
        "km" => "en-km",
        "uz" => "uz",
        "kk" | "ky" => "kk-ky",
        "ku" | "kmr" | "ckb" => "ku",
        "ka" | "hy" => "ka-hy",
        "tt" | "ba" => "tt-ba",
        "mn" => "mn",
        "tg" => "tg",
        "tk" => "tk",
        "am" => "am",
        _ => return None,
    };

    find_pack(pack_id)
}

/// Compare two language codes ignoring ASCII case and `-`/`_` separator differences.
fn same_lang_code(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes().zip(b.bytes()).all(|(x, y)| {
            x.eq_ignore_ascii_case(&y) || (matches!(x, b'-' | b'_') && matches!(y, b'-' | b'_'))
        })
}

/// Map a requested BCP-47/ISO language tag to one exact code inside `model_langs`.
#[must_use]
pub fn resolve_model_lang_code<'a>(requested: &str, model_langs: &[&'a str]) -> Option<&'a str> {
    let trimmed = requested.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return None;
    }

    // 1. Exact match (case- and '-'/'_'-insensitive).
    if let Some(&code) = model_langs.iter().find(|c| same_lang_code(c, trimmed)) {
        return Some(code);
    }

    let normalized = trimmed.replace('_', "-").to_lowercase();
    let base = normalized.split('-').next().unwrap_or("");

    // 2. Well-known Home Assistant / BCP-47 aliases for TinyASR variant codes.
    let alias_candidates: &[&str] = match normalized.as_str() {
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" | "zh-hant-tw" | "zh-hant-hk" => {
            &["zh-Hant", "zh-Hans"]
        }
        "zh" | "zh-cn" | "zh-sg" | "zh-hans" | "zh-hans-cn" => &["zh-Hans", "zh-Hant"],
        "nb" | "nb-no" | "no" | "no-no" => &["no-Bokmål", "no"],
        "nn" | "nn-no" => &["no-Nynorsk", "no"],
        "kmr" => &["ku-Kurmanji", "ku"],
        "ckb" => &["ku-Sorani", "ku"],
        "sr-latn" | "sr-latn-rs" => &["sr_latn", "sr"],
        "sr-cyrl" | "sr-cyrl-rs" => &["sr"],
        "uz-cyrl" | "uz-cyrl-uz" => &["uz-Cyrl", "uz-Latn"],
        "uz-latn" | "uz-latn-uz" => &["uz-Latn", "uz-Cyrl"],
        _ if normalized.starts_with("nb-") => &["no-Bokmål", "no"],
        _ if normalized.starts_with("nn-") => &["no-Nynorsk", "no"],
        _ if normalized.starts_with("zh-hant") => &["zh-Hant", "zh-Hans"],
        _ if normalized.starts_with("zh-hans") => &["zh-Hans", "zh-Hant"],
        _ if normalized.starts_with("sr-latn") => &["sr_latn", "sr"],
        _ => &[],
    };

    for candidate in alias_candidates {
        if let Some(&code) = model_langs.iter().find(|c| same_lang_code(c, candidate)) {
            return Some(code);
        }
    }

    // 3. Match by base subtag against a model code's base subtag.
    if !base.is_empty() {
        if let Some(&code) = model_langs.iter().find(|c| {
            c.split(['-', '_'])
                .next()
                .is_some_and(|cb| cb.eq_ignore_ascii_case(base))
        }) {
            return Some(code);
        }
    }

    None
}

/// All Home Assistant-friendly language codes supported by a given pack.
#[must_use]
pub fn advertised_languages_for_pack(pack: &ModelPack) -> Vec<String> {
    let mut langs = Vec::with_capacity(pack.langs.len() + 4);
    for &code in pack.langs {
        let ha_code = code.replace('_', "-");
        if !langs.contains(&ha_code) {
            langs.push(ha_code);
        }
        if let Some((base, _)) = code.split_once(['-', '_']) {
            let base_owned = base.to_owned();
            if !langs.contains(&base_owned) {
                langs.push(base_owned);
            }
        }
    }
    if pack.id == "nl-sv-no-da-is-af" {
        for extra in ["nb", "nn"] {
            let s = extra.to_owned();
            if !langs.contains(&s) {
                langs.push(s);
            }
        }
    } else if pack.id == "ku" {
        for extra in ["kmr", "ckb"] {
            let s = extra.to_owned();
            if !langs.contains(&s) {
                langs.push(s);
            }
        }
    }
    langs
}

/// All Home Assistant-friendly language codes across the full TinyASR catalog.
#[must_use]
pub fn all_advertised_languages() -> Vec<String> {
    let mut out = Vec::new();
    for pack in MODEL_PACKS {
        for lang in advertised_languages_for_pack(pack) {
            if !out.contains(&lang) {
                out.push(lang);
            }
        }
    }
    out
}

/// Deduplicated list of base languages known to the catalog (for `tinylid` candidate selection).
#[must_use]
pub fn lid_candidates() -> Vec<&'static str> {
    let mut out = Vec::new();
    for pack in MODEL_PACKS {
        for &lang in pack.langs {
            let base = lang.split(['-', '_']).next().unwrap_or(lang);
            if !out.contains(&base) {
                out.push(base);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_all_38_packs() {
        assert_eq!(MODEL_PACKS.len(), 38);
        for pack in MODEL_PACKS {
            assert!(!pack.id.is_empty());
            assert!(!pack.langs.is_empty());
            assert_eq!(find_pack(pack.id), Some(pack));
            assert_eq!(find_pack(&pack.filename()), Some(pack));
        }
    }

    #[test]
    fn resolves_bcp47_and_variant_language_codes() {
        assert_eq!(
            resolve_pack_for_language("en-US").map(|p| p.id),
            Some("en-ru-uk")
        );
        assert_eq!(
            resolve_pack_for_language("pt-BR").map(|p| p.id),
            Some("en-es-it-pt")
        );
        assert_eq!(resolve_pack_for_language("bn").map(|p| p.id), Some("bn"));
        assert_eq!(resolve_pack_for_language("fa-IR").map(|p| p.id), Some("fa"));
        assert_eq!(
            resolve_pack_for_language("nb-NO").map(|p| p.id),
            Some("nl-sv-no-da-is-af")
        );
        assert_eq!(
            resolve_pack_for_language("nn").map(|p| p.id),
            Some("nl-sv-no-da-is-af")
        );
        assert_eq!(resolve_pack_for_language("zh-TW").map(|p| p.id), Some("zh"));
        assert_eq!(resolve_pack_for_language("auto"), None);

        assert_eq!(
            resolve_model_lang_code("en-US", &["en", "ru", "uk"]),
            Some("en")
        );
        assert_eq!(
            resolve_model_lang_code("zh-TW", &["zh-Hans", "zh-Hant"]),
            Some("zh-Hant")
        );
        assert_eq!(
            resolve_model_lang_code("zh-CN", &["zh-Hans", "zh-Hant"]),
            Some("zh-Hans")
        );
        assert_eq!(
            resolve_model_lang_code("nb-NO", &["nl", "no-Bokmål", "no-Nynorsk"]),
            Some("no-Bokmål")
        );
        assert_eq!(
            resolve_model_lang_code("nn", &["nl", "no-Bokmål", "no-Nynorsk"]),
            Some("no-Nynorsk")
        );
        assert_eq!(
            resolve_model_lang_code("sr-Latn", &["bg", "sr", "sr_latn"]),
            Some("sr_latn")
        );
        assert_eq!(
            resolve_model_lang_code("ckb", &["ku-Kurmanji", "ku-Sorani"]),
            Some("ku-Sorani")
        );
        assert_eq!(
            resolve_model_lang_code("ar-EG", &["ar", "ar-EG", "ar-Gulf"]),
            Some("ar-EG")
        );
        assert_eq!(resolve_model_lang_code("de", &["en", "ru", "uk"]), None);
    }

    #[test]
    fn advertised_languages_include_ha_aliases() {
        let all = all_advertised_languages();
        for required in [
            "en", "ru", "uk", "es", "fr", "de", "zh", "zh-Hans", "zh-Hant", "nb", "nn", "sr-Latn",
        ] {
            assert!(all.iter().any(|l| l == required), "missing {required}");
        }
    }
}
