// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Multilingual language catalog for Whisper Large-v3/Turbo (all 100 official languages: 99 + `yue`), GigaAM-v3, and TinyASR.
//!
//! Displays native endonyms (`العربية`, `中文`, `Русский`, ...) with cross-language search across
//! native text, English name, Russian name, ISO code, and common aliases.

use crate::asr::ModelKind;
use crate::ui::i18n::UiLang;

/// Static metadata entry describing one supported recognition language.
#[derive(Clone, Copy, Debug)]
pub struct LanguageEntry {
    pub code: &'static str,
    pub native: &'static str,
    pub en: &'static str,
    pub ru: &'static str,
    pub aliases: &'static [&'static str],
}

/// Dynamic language option returned for a specific active model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageOption {
    pub code: String,
    pub native: String,
    pub en: String,
    pub ru: String,
    pub aliases: Vec<String>,
}

impl From<&LanguageEntry> for LanguageOption {
    fn from(e: &LanguageEntry) -> Self {
        Self {
            code: e.code.to_string(),
            native: e.native.to_string(),
            en: e.en.to_string(),
            ru: e.ru.to_string(),
            aliases: e.aliases.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

/// Language selection rules for the currently active model.
#[derive(Clone, Debug)]
pub struct ModelLanguageSpec {
    pub allow_auto: bool,
    pub locked_single: bool,
    pub entries: Vec<LanguageOption>,
}

/// Complete list of all 100 official Whisper Large-v3 / Turbo recognition languages in native script (99 + `yue`).
pub static WHISPER_LANGUAGES: &[LanguageEntry] = &[
    LanguageEntry { code: "en", native: "English", en: "English", ru: "Английский", aliases: &["eng"] },
    LanguageEntry { code: "ru", native: "Русский", en: "Russian", ru: "Русский", aliases: &["rus"] },
    LanguageEntry { code: "uk", native: "Українська", en: "Ukrainian", ru: "Украинский", aliases: &["ukr"] },
    LanguageEntry { code: "zh", native: "中文", en: "Chinese", ru: "Китайский", aliases: &["mandarin", "chinese", "putonghua", "cmn"] },
    LanguageEntry { code: "de", native: "Deutsch", en: "German", ru: "Немецкий", aliases: &["german", "deu", "ger"] },
    LanguageEntry { code: "es", native: "Español", en: "Spanish", ru: "Испанский", aliases: &["spanish", "castilian", "spa"] },
    LanguageEntry { code: "fr", native: "Français", en: "French", ru: "Французский", aliases: &["french", "fra", "fre"] },
    LanguageEntry { code: "it", native: "Italiano", en: "Italian", ru: "Итальянский", aliases: &["italian", "ita"] },
    LanguageEntry { code: "pt", native: "Português", en: "Portuguese", ru: "Португальский", aliases: &["portuguese", "por"] },
    LanguageEntry { code: "ja", native: "日本語", en: "Japanese", ru: "Японский", aliases: &["japanese", "jpn", "nihongo"] },
    LanguageEntry { code: "ko", native: "한국어", en: "Korean", ru: "Корейский", aliases: &["korean", "kor", "hangul"] },
    LanguageEntry { code: "ar", native: "العربية", en: "Arabic", ru: "Арабский", aliases: &["arabic", "ara", "al-arabiyya"] },
    LanguageEntry { code: "tr", native: "Türkçe", en: "Turkish", ru: "Турецкий", aliases: &["turkish", "tur"] },
    LanguageEntry { code: "pl", native: "Polski", en: "Polish", ru: "Польский", aliases: &["polish", "pol"] },
    LanguageEntry { code: "nl", native: "Nederlands", en: "Dutch", ru: "Нидерландский", aliases: &["dutch", "голландский", "nld", "flemish"] },
    LanguageEntry { code: "sv", native: "Svenska", en: "Swedish", ru: "Шведский", aliases: &["swedish", "swe"] },
    LanguageEntry { code: "fi", native: "Suomi", en: "Finnish", ru: "Финский", aliases: &["finnish", "fin"] },
    LanguageEntry { code: "no", native: "Norsk", en: "Norwegian", ru: "Норвежский", aliases: &["norwegian", "nor", "bokmal"] },
    LanguageEntry { code: "da", native: "Dansk", en: "Danish", ru: "Датский", aliases: &["danish", "dan"] },
    LanguageEntry { code: "cs", native: "Čeština", en: "Czech", ru: "Чешский", aliases: &["czech", "ces"] },
    LanguageEntry { code: "sk", native: "Slovenčina", en: "Slovak", ru: "Словацкий", aliases: &["slovak", "slk"] },
    LanguageEntry { code: "bg", native: "Български", en: "Bulgarian", ru: "Болгарский", aliases: &["bulgarian", "bul"] },
    LanguageEntry { code: "ro", native: "Română", en: "Romanian", ru: "Румынский", aliases: &["romanian", "moldavian", "ron"] },
    LanguageEntry { code: "hu", native: "Magyar", en: "Hungarian", ru: "Венгерский", aliases: &["hungarian", "hun"] },
    LanguageEntry { code: "el", native: "Ελληνικά", en: "Greek", ru: "Греческий", aliases: &["greek", "ell", "hellenic"] },
    LanguageEntry { code: "he", native: "עברית", en: "Hebrew", ru: "Иврит", aliases: &["hebrew", "ivrit", "heb", "iw"] },
    LanguageEntry { code: "fa", native: "فارسی", en: "Persian", ru: "Персидский", aliases: &["persian", "farsi", "фарси", "fas"] },
    LanguageEntry { code: "hi", native: "हिन्दी", en: "Hindi", ru: "Хинди", aliases: &["hindi", "hin"] },
    LanguageEntry { code: "th", native: "ไทย", en: "Thai", ru: "Тайский", aliases: &["thai", "tha"] },
    LanguageEntry { code: "vi", native: "Tiếng Việt", en: "Vietnamese", ru: "Вьетнамский", aliases: &["vietnamese", "vie"] },
    LanguageEntry { code: "id", native: "Bahasa Indonesia", en: "Indonesian", ru: "Индонезийский", aliases: &["indonesian", "ind"] },
    LanguageEntry { code: "ms", native: "Bahasa Melayu", en: "Malay", ru: "Малайский", aliases: &["malay", "msa"] },
    LanguageEntry { code: "be", native: "Беларуская", en: "Belarusian", ru: "Белорусский", aliases: &["belarusian", "bel"] },
    LanguageEntry { code: "kk", native: "Қазақша", en: "Kazakh", ru: "Казахский", aliases: &["kazakh", "kaz"] },
    LanguageEntry { code: "ka", native: "ქართული", en: "Georgian", ru: "Грузинский", aliases: &["georgian", "kat"] },
    LanguageEntry { code: "hy", native: "Հայերեն", en: "Armenian", ru: "Армянский", aliases: &["armenian", "hye"] },
    LanguageEntry { code: "az", native: "Azərbaycan", en: "Azerbaijani", ru: "Азербайджанский", aliases: &["azerbaijani", "azeri", "aze"] },
    LanguageEntry { code: "uz", native: "Oʻzbekcha", en: "Uzbek", ru: "Узбекский", aliases: &["uzbek", "uzb"] },
    LanguageEntry { code: "et", native: "Eesti", en: "Estonian", ru: "Эстонский", aliases: &["estonian", "est"] },
    LanguageEntry { code: "lv", native: "Latviešu", en: "Latvian", ru: "Латышский", aliases: &["latvian", "lav"] },
    LanguageEntry { code: "lt", native: "Lietuvių", en: "Lithuanian", ru: "Литовский", aliases: &["lithuanian", "lit"] },
    LanguageEntry { code: "sr", native: "Српски", en: "Serbian", ru: "Сербский", aliases: &["serbian", "srp"] },
    LanguageEntry { code: "hr", native: "Hrvatski", en: "Croatian", ru: "Хорватский", aliases: &["croatian", "hrv"] },
    LanguageEntry { code: "sl", native: "Slovenščina", en: "Slovenian", ru: "Словенский", aliases: &["slovenian", "slovene", "slv"] },
    LanguageEntry { code: "mk", native: "Македонски", en: "Macedonian", ru: "Македонский", aliases: &["macedonian", "mkd"] },
    LanguageEntry { code: "bs", native: "Bosanski", en: "Bosnian", ru: "Боснийский", aliases: &["bosnian", "bos"] },
    LanguageEntry { code: "sq", native: "Shqip", en: "Albanian", ru: "Албанский", aliases: &["albanian", "sqi"] },
    LanguageEntry { code: "ca", native: "Català", en: "Catalan", ru: "Каталанский", aliases: &["catalan", "valencian", "cat"] },
    LanguageEntry { code: "gl", native: "Galego", en: "Galician", ru: "Галисийский", aliases: &["galician", "glg"] },
    LanguageEntry { code: "eu", native: "Euskara", en: "Basque", ru: "Баскский", aliases: &["basque", "eus"] },
    LanguageEntry { code: "is", native: "Íslenska", en: "Icelandic", ru: "Исландский", aliases: &["icelandic", "isl"] },
    LanguageEntry { code: "mt", native: "Malti", en: "Maltese", ru: "Мальтийский", aliases: &["maltese", "mlt"] },
    LanguageEntry { code: "cy", native: "Cymraeg", en: "Welsh", ru: "Валлийский", aliases: &["welsh", "cym"] },
    LanguageEntry { code: "br", native: "Brezhoneg", en: "Breton", ru: "Бретонский", aliases: &["breton", "bre"] },
    LanguageEntry { code: "af", native: "Afrikaans", en: "Afrikaans", ru: "Африкаанс", aliases: &["afrikaans", "afr"] },
    LanguageEntry { code: "sw", native: "Kiswahili", en: "Swahili", ru: "Суахили", aliases: &["swahili", "swa"] },
    LanguageEntry { code: "am", native: "አማርኛ", en: "Amharic", ru: "Амхарский", aliases: &["amharic", "amh"] },
    LanguageEntry { code: "bn", native: "বাংলা", en: "Bengali", ru: "Бенгальский", aliases: &["bengali", "bangla", "ben"] },
    LanguageEntry { code: "ur", native: "اردو", en: "Urdu", ru: "Урду", aliases: &["urdu", "urd"] },
    LanguageEntry { code: "pa", native: "ਪੰਜਾਬੀ", en: "Punjabi", ru: "Панджаби", aliases: &["punjabi", "panjabi", "pan"] },
    LanguageEntry { code: "gu", native: "ગુજરાતી", en: "Gujarati", ru: "Гуджарати", aliases: &["gujarati", "guj"] },
    LanguageEntry { code: "mr", native: "मराठी", en: "Marathi", ru: "Маратхи", aliases: &["marathi", "mar"] },
    LanguageEntry { code: "ta", native: "தமிழ்", en: "Tamil", ru: "Тамильский", aliases: &["tamil", "tam"] },
    LanguageEntry { code: "te", native: "తెలుగు", en: "Telugu", ru: "Телугу", aliases: &["telugu", "tel"] },
    LanguageEntry { code: "kn", native: "ಕನ್ನಡ", en: "Kannada", ru: "Каннада", aliases: &["kannada", "kan"] },
    LanguageEntry { code: "ml", native: "മലയാളം", en: "Malayalam", ru: "Малаялам", aliases: &["malayalam", "mal"] },
    LanguageEntry { code: "si", native: "සිංහල", en: "Sinhala", ru: "Сингальский", aliases: &["sinhala", "sinhalese", "sin"] },
    LanguageEntry { code: "ne", native: "नेपाली", en: "Nepali", ru: "Непальский", aliases: &["nepali", "nep"] },
    LanguageEntry { code: "tl", native: "Tagalog", en: "Tagalog", ru: "Тагальский", aliases: &["filipino", "tagalog", "tgl"] },
    LanguageEntry { code: "my", native: "မြန်မာဘာသာ", en: "Myanmar", ru: "Бирманский", aliases: &["burmese", "myanmar", "mya"] },
    LanguageEntry { code: "km", native: "ភាសាខ្មែរ", en: "Khmer", ru: "Кхмерский", aliases: &["khmer", "cambodian", "khm"] },
    LanguageEntry { code: "lo", native: "ລາວ", en: "Lao", ru: "Лаосский", aliases: &["lao", "laotian"] },
    LanguageEntry { code: "mn", native: "Монгол", en: "Mongolian", ru: "Монгольский", aliases: &["mongolian", "mon"] },
    LanguageEntry { code: "bo", native: "བོད་ཡིག", en: "Tibetan", ru: "Тибетский", aliases: &["tibetan", "bod"] },
    LanguageEntry { code: "ps", native: "پښتو", en: "Pashto", ru: "Пушту", aliases: &["pashto", "pushto", "pus"] },
    LanguageEntry { code: "sd", native: "سنڌي", en: "Sindhi", ru: "Синдхи", aliases: &["sindhi", "snd"] },
    LanguageEntry { code: "as", native: "অসমীয়া", en: "Assamese", ru: "Ассамский", aliases: &["assamese", "asm"] },
    LanguageEntry { code: "sa", native: "संस्कृतम्", en: "Sanskrit", ru: "Санскрит", aliases: &["sanskrit", "san"] },
    LanguageEntry { code: "tg", native: "Тоҷикӣ", en: "Tajik", ru: "Таджикский", aliases: &["tajik", "tgk"] },
    LanguageEntry { code: "tk", native: "Türkmençe", en: "Turkmen", ru: "Туркменский", aliases: &["turkmen", "tuk"] },
    LanguageEntry { code: "tt", native: "Татарча", en: "Tatar", ru: "Татарский", aliases: &["tatar", "tat"] },
    LanguageEntry { code: "ba", native: "Башҡортса", en: "Bashkir", ru: "Башкирский", aliases: &["bashkir", "bak"] },
    LanguageEntry { code: "yi", native: "ייִדיש", en: "Yiddish", ru: "Идиш", aliases: &["yiddish", "yid"] },
    LanguageEntry { code: "la", native: "Latina", en: "Latin", ru: "Латинский", aliases: &["latin", "lat"] },
    LanguageEntry { code: "lb", native: "Lëtzebuergesch", en: "Luxembourgish", ru: "Люксембургский", aliases: &["luxembourgish", "ltz"] },
    LanguageEntry { code: "fo", native: "Føroyskt", en: "Faroese", ru: "Фарерский", aliases: &["faroese", "fao"] },
    LanguageEntry { code: "nn", native: "Nynorsk", en: "Nynorsk", ru: "Нюнорск", aliases: &["nynorsk", "norwegian nynorsk"] },
    LanguageEntry { code: "oc", native: "Occitan", en: "Occitan", ru: "Окситанский", aliases: &["occitan", "oci"] },
    LanguageEntry { code: "mi", native: "Te Reo Māori", en: "Maori", ru: "Маори", aliases: &["maori", "mri"] },
    LanguageEntry { code: "haw", native: "ʻŌlelo Hawaiʻi", en: "Hawaiian", ru: "Гавайский", aliases: &["hawaiian"] },
    LanguageEntry { code: "jw", native: "Basa Jawa", en: "Javanese", ru: "Яванский", aliases: &["javanese", "jv"] },
    LanguageEntry { code: "su", native: "Basa Sunda", en: "Sundanese", ru: "Сунданский", aliases: &["sundanese", "sun"] },
    LanguageEntry { code: "ht", native: "Kreyòl Ayisyen", en: "Haitian Creole", ru: "Гаитянский креольский", aliases: &["haitian", "creole", "hat"] },
    LanguageEntry { code: "ln", native: "Lingála", en: "Lingala", ru: "Лингала", aliases: &["lingala", "lin"] },
    LanguageEntry { code: "ha", native: "Hausa", en: "Hausa", ru: "Хауса", aliases: &["hausa", "hau"] },
    LanguageEntry { code: "yo", native: "Yorùbá", en: "Yoruba", ru: "Йоруба", aliases: &["yoruba", "yor"] },
    LanguageEntry { code: "sn", native: "ChiShona", en: "Shona", ru: "Шона", aliases: &["shona", "sna"] },
    LanguageEntry { code: "so", native: "Soomaali", en: "Somali", ru: "Сомалийский", aliases: &["somali", "som"] },
    LanguageEntry { code: "mg", native: "Malagasy", en: "Malagasy", ru: "Малагасийский", aliases: &["malagasy", "mlg"] },
    LanguageEntry { code: "yue", native: "粵語", en: "Cantonese", ru: "Кантонский", aliases: &["cantonese", "yue", "chinese"] },
];

/// Look up a static language entry by ISO code (handles `_`/`-` and script subtags like `uz-Cyrl`).
pub fn find_language(code: &str) -> Option<&'static LanguageEntry> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace('_', "-");
    if let Some(exact) = WHISPER_LANGUAGES
        .iter()
        .find(|e| e.code.eq_ignore_ascii_case(&normalized))
    {
        return Some(exact);
    }
    let base = normalized.split('-').next().unwrap_or(&normalized);
    WHISPER_LANGUAGES
        .iter()
        .find(|e| e.code.eq_ignore_ascii_case(base))
}

/// Convert an arbitrary language code (e.g., from a TinyASR `.tzf` pack) to a [`LanguageOption`].
pub fn option_from_code(code: &str) -> LanguageOption {
    let clean = code.trim();
    if let Some(entry) = find_language(clean) {
        let mut opt = LanguageOption::from(entry);
        opt.code = clean.to_string();
        opt
    } else {
        LanguageOption {
            code: clean.to_string(),
            native: clean.to_string(),
            en: clean.to_string(),
            ru: clean.to_string(),
            aliases: Vec::new(),
        }
    }
}

/// Return the selectable language specification for `kind`.
///
/// For `TinyAsr`, pass `tinyasr_pack_langs` from the loaded `.tzf` when available; otherwise
/// falls back to parsing the `pack_id` segments.
pub fn languages_for_model(
    kind: &ModelKind,
    tinyasr_pack_langs: Option<&[String]>,
) -> ModelLanguageSpec {
    match kind {
        ModelKind::GigaAmV3E2eRnnt => {
            let ru = find_language("ru")
                .map(LanguageOption::from)
                .expect("ru in catalog");
            ModelLanguageSpec {
                allow_auto: false,
                locked_single: true,
                entries: vec![ru],
            }
        }
        ModelKind::TinyAsr { pack_id } => {
            let codes: Vec<String> = match tinyasr_pack_langs {
                Some(list) if !list.is_empty() => list.to_vec(),
                _ => pack_id
                    .split('-')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect(),
            };
            let entries: Vec<LanguageOption> = codes.iter().map(|c| option_from_code(c)).collect();
            let allow_auto = entries.len() > 1;
            let locked_single = entries.len() == 1;
            ModelLanguageSpec {
                allow_auto,
                locked_single,
                entries,
            }
        }
        ModelKind::WhisperLargeV3Turbo | ModelKind::WhisperLargeV3 => ModelLanguageSpec {
            allow_auto: true,
            locked_single: false,
            entries: WHISPER_LANGUAGES.iter().map(LanguageOption::from).collect(),
        },
    }
}

/// Cross-language search matcher: every whitespace token in `query` must match at least one of
/// the language's native name, English name, Russian name, ISO code, or aliases.
pub fn matches_language_query(opt: &LanguageOption, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay_native = opt.native.to_lowercase();
    let hay_en = opt.en.to_lowercase();
    let hay_ru = opt.ru.to_lowercase();
    let hay_code = opt.code.to_lowercase();
    let hay_aliases: Vec<String> = opt.aliases.iter().map(|a| a.to_lowercase()).collect();

    q.split_whitespace().all(|tok| {
        hay_native.contains(tok)
            || hay_en.contains(tok)
            || hay_ru.contains(tok)
            || hay_code.contains(tok)
            || hay_aliases.iter().any(|a| a.contains(tok))
    })
}

/// Primary row label displayed in native script (e.g., `"العربية"`).
pub fn display_title(opt: &LanguageOption) -> String {
    opt.native.clone()
}

/// Secondary row subtitle showing localized name + code (e.g., `"Arabic · ar"` / `"Арабский · ar"`).
pub fn display_subtitle(opt: &LanguageOption, ui_lang: UiLang) -> String {
    let localized = match ui_lang {
        UiLang::En => opt.en.as_str(),
        UiLang::Ru => opt.ru.as_str(),
    };
    if localized.eq_ignore_ascii_case(&opt.native) {
        opt.code.clone()
    } else {
        format!("{localized} · {}", opt.code)
    }
}

/// Resolve a saved preference against this engine without overwriting it when
/// switching temporarily to a model with a smaller language catalog.
pub fn effective_language(
    kind: &ModelKind,
    loaded: &[String],
    preferred: &crate::config::LanguageChoice,
) -> crate::config::LanguageChoice {
    use crate::config::LanguageChoice;
    let spec = languages_for_model(kind, Some(loaded));
    if spec.locked_single {
        return LanguageChoice::from_token(&spec.entries[0].code);
    }
    preferred.as_iso_code()
        .and_then(|code| spec.entries.iter().find(|e| e.code.eq_ignore_ascii_case(code)))
        .map(|entry| LanguageChoice::from_token(&entry.code))
        .unwrap_or(LanguageChoice::Auto)
}

#[test]
fn switching_away_from_whisper_does_not_send_an_unsupported_language_to_tinyasr() {
    use crate::config::LanguageChoice;
    let french = LanguageChoice::Code("fr".into());
    let pack = ModelKind::from_id("tinyasr:en-ru-uk").unwrap();
    assert_eq!(effective_language(&pack, &[], &french), LanguageChoice::Auto);
    assert_eq!(effective_language(&pack, &["en".into()], &french), LanguageChoice::English);
    assert_eq!(effective_language(&ModelKind::GigaAmV3E2eRnnt, &[], &french), LanguageChoice::Russian);
    assert_eq!(effective_language(&ModelKind::WhisperLargeV3Turbo, &[], &french), french);
}
