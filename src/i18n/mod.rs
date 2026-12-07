//! Translations for user-facing text (web and fixed bot replies). Catalogs live in `locales/`.

pub const LOCALES: [&str; 2] = ["en", "pt-BR"];

type Catalog = serde_json::Map<String, serde_json::Value>;

fn catalog(locale: &str) -> &'static Catalog {
    static EN: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    static PT_BR: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    let parse = |raw: &str| serde_json::from_str(raw).expect("invalid locale catalog");
    match locale {
        "pt-BR" => PT_BR.get_or_init(|| parse(include_str!("../../locales/pt-BR.json"))),
        _ => EN.get_or_init(|| parse(include_str!("../../locales/en.json"))),
    }
}

/// Text for `key` in `locale`, falling back to English, then to the key itself.
pub fn t(locale: &str, key: &str) -> String {
    [catalog(locale), catalog("en")]
        .iter()
        .find_map(|c| c.get(key)?.as_str())
        .unwrap_or(key)
        .to_string()
}

/// Picks a supported locale: explicit choice (cookie) first, then Accept-Language, then default.
pub fn negotiate(cookie: Option<&str>, accept_language: Option<&str>, default: &str) -> String {
    if let Some(c) = cookie.filter(|c| LOCALES.contains(c)) {
        return c.to_string();
    }
    let from_header = accept_language
        .into_iter()
        .flat_map(|h| h.split(','))
        .find_map(|tag| {
            let tag = tag.split(';').next()?.trim().to_lowercase();
            if tag.starts_with("pt") {
                Some("pt-BR")
            } else if tag.starts_with("en") {
                Some("en")
            } else {
                None
            }
        });
    from_header.unwrap_or(default).to_string()
}

/// BRL amount formatted for the locale.
pub fn money(locale: &str, value: f64) -> String {
    let (thousands, decimal) = if locale == "pt-BR" {
        ('.', ',')
    } else {
        (',', '.')
    };
    let cents = (value.abs() * 100.0).round() as u64;
    let int = (cents / 100).to_string();
    let mut grouped = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            grouped.push(thousands);
        }
        grouped.push(ch);
    }
    let sign = if value < 0.0 && cents > 0 { "-" } else { "" };
    format!("{sign}R$ {grouped}{decimal}{:02}", cents % 100)
}

/// A YYYY-MM-DD day as people write it in the locale: "06/12/2026" in pt-BR. Anything else is
/// returned unchanged.
/// A stored phone (digits with country code) for display: Brazilian numbers as
/// +55 (DDD) 98765-4321, anything else as +digits.
pub fn phone(digits: &str) -> String {
    match (digits.strip_prefix("55"), digits.len()) {
        (Some(br), 12 | 13) => {
            let (ddd, number) = br.split_at(2);
            let (head, tail) = number.split_at(number.len() - 4);
            format!("+55 ({ddd}) {head}-{tail}")
        }
        _ if digits.is_empty() => String::new(),
        _ => format!("+{digits}"),
    }
}

pub fn date(locale: &str, iso: &str) -> String {
    match (locale, iso.split('-').collect::<Vec<_>>().as_slice()) {
        ("pt-BR", [y, m, d]) if y.len() == 4 => format!("{d}/{m}/{y}"),
        _ => iso.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, Value};

    fn catalog(locale: &str) -> Map<String, Value> {
        let raw = match locale {
            "en" => include_str!("../../locales/en.json"),
            _ => include_str!("../../locales/pt-BR.json"),
        };
        serde_json::from_str(raw).unwrap()
    }

    #[test]
    fn every_locale_has_every_key() {
        let en = catalog("en");
        for locale in LOCALES {
            let other = catalog(locale);
            let mut a: Vec<_> = en.keys().collect();
            let mut b: Vec<_> = other.keys().collect();
            a.sort();
            b.sort();
            assert_eq!(a, b, "{locale}");
        }
    }

    #[test]
    fn translates_and_falls_back() {
        assert!(t("pt-BR", "chat.unregistered").contains("cadastrado"));
        assert!(t("en", "chat.unregistered").contains("not registered"));
        assert!(t("fr", "chat.unregistered").contains("not registered"));
        assert_eq!(t("en", "missing.key"), "missing.key");
    }

    #[test]
    fn negotiation_order() {
        assert_eq!(negotiate(Some("en"), Some("pt-BR"), "pt-BR"), "en");
        assert_eq!(negotiate(Some("xx"), Some("en-US,en;q=0.9"), "pt-BR"), "en");
        assert_eq!(negotiate(None, Some("pt-PT,pt;q=0.9"), "en"), "pt-BR");
        assert_eq!(negotiate(None, Some("fr-FR"), "pt-BR"), "pt-BR");
        assert_eq!(negotiate(None, None, "pt-BR"), "pt-BR");
    }

    #[test]
    fn phones_format_brazil_with_ddd() {
        assert_eq!(phone("5588987654321"), "+55 (88) 98765-4321");
        assert_eq!(phone("558834567890"), "+55 (88) 3456-7890");
        assert_eq!(phone("15551234567"), "+15551234567");
        assert_eq!(phone(""), "");
    }

    #[test]
    fn dates_follow_the_locale() {
        assert_eq!(date("pt-BR", "2026-12-06"), "06/12/2026");
        assert_eq!(date("en", "2026-12-06"), "2026-12-06");
        assert_eq!(date("pt-BR", ""), "");
        assert_eq!(date("pt-BR", "whenever"), "whenever");
    }

    #[test]
    fn money_formats() {
        assert_eq!(money("pt-BR", 1234.5), "R$ 1.234,50");
        assert_eq!(money("en", 1234.5), "R$ 1,234.50");
        assert_eq!(money("pt-BR", -400.0), "-R$ 400,00");
        assert_eq!(money("en", 0.0), "R$ 0.00");
        assert_eq!(money("pt-BR", 1234567.891), "R$ 1.234.567,89");
    }
}
