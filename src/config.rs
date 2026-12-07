//! Runtime configuration, read from the environment (loaded from .env by mise).

pub struct Config {
    pub ollama_base_url: String,
    pub ollama_api_key: String,
    pub ollama_model: String,
    pub db_path: String,
    /// SQLCipher key for the database file. Empty: the file is not encrypted.
    pub db_key: String,
    pub wa_db_path: String,
    /// Phone number of the bot account (digits only) used for pair-code linking.
    pub wa_phone: Option<String>,
    /// Chat JIDs the bot answers in. Empty: answers nowhere and logs incoming chat ids.
    pub allowed_chats: Vec<String>,
    pub log_dir: String,
    pub env: String,
    pub bind: String,
    /// Locale for people the bot does not know yet.
    pub default_locale: String,
    /// Password for /admin. None disables the admin area.
    pub admin_password: Option<String>,
    /// Public base URL (no trailing slash): OAuth issuer and MCP resource identifier.
    pub public_url: String,
    /// Bot token from @BotFather. None disables Telegram.
    pub telegram_token: Option<String>,
}

impl Config {
    pub fn from(get: impl Fn(&str) -> Option<String>) -> Self {
        let var = |k: &str, default: &str| {
            get(k)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| default.to_string())
        };
        Self {
            ollama_base_url: var("OLLAMA_BASE_URL", "https://ollama.com"),
            ollama_api_key: var("OLLAMA_API_KEY", ""),
            ollama_model: var("OLLAMA_MODEL", "deepseek-v4.1-flash:1017"),
            db_path: var("DB_PATH", "chatice.db"),
            db_key: var("DB_KEY", ""),
            wa_db_path: var("WA_DB_PATH", "whatsapp.db"),
            wa_phone: Some(var("WA_PHONE", "")).filter(|v| !v.is_empty()),
            allowed_chats: var("ALLOWED_CHATS", "")
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect(),
            log_dir: var("LOG_DIR", "logs"),
            env: var("APP_ENV", "dev"),
            bind: var("BIND", "127.0.0.1:3000"),
            default_locale: var("DEFAULT_LOCALE", "pt-BR"),
            public_url: var("PUBLIC_URL", "http://localhost:3000")
                .trim_end_matches('/')
                .to_string(),
            admin_password: Some(var("ADMIN_PASSWORD", "")).filter(|v| !v.is_empty()),
            telegram_token: Some(var("TELEGRAM_BOT_TOKEN", "")).filter(|v| !v.is_empty()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> Config {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from(|k| map.get(k).cloned())
    }

    #[test]
    fn defaults() {
        let c = cfg(&[]);
        assert_eq!(c.ollama_base_url, "https://ollama.com");
        assert_eq!(c.ollama_api_key, "");
        assert_eq!(c.ollama_model, "deepseek-v4.1-flash:1017");
        assert_eq!(c.db_path, "chatice.db");
        assert_eq!(c.wa_db_path, "whatsapp.db");
        assert_eq!(c.wa_phone, None);
        assert!(c.allowed_chats.is_empty());
        assert_eq!(c.log_dir, "logs");
        assert_eq!(c.env, "dev");
        assert_eq!(c.bind, "127.0.0.1:3000");
        assert_eq!(c.default_locale, "pt-BR");
        assert_eq!(c.admin_password, None);
        assert_eq!(c.public_url, "http://localhost:3000");
        assert_eq!(c.telegram_token, None);
    }

    #[test]
    fn parses_lists_and_ignores_blanks() {
        let c = cfg(&[
            ("ALLOWED_CHATS", " 123@g.us, ,456@s.whatsapp.net "),
            ("WA_PHONE", ""),
            ("OLLAMA_MODEL", "other"),
            ("ADMIN_PASSWORD", "s3cret"),
            ("TELEGRAM_BOT_TOKEN", "123:abc"),
            ("PUBLIC_URL", "https://chatice.example/"),
        ]);
        assert_eq!(c.public_url, "https://chatice.example");
        assert_eq!(c.admin_password.as_deref(), Some("s3cret"));
        assert_eq!(c.telegram_token.as_deref(), Some("123:abc"));
        assert_eq!(c.allowed_chats, vec!["123@g.us", "456@s.whatsapp.net"]);
        assert_eq!(c.wa_phone, None);
        assert_eq!(c.ollama_model, "other");
    }
}
