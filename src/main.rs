mod agent;
mod api;
mod auth;
mod chat;
mod config;
mod domain;
mod i18n;
mod logging;
mod mcp;
mod store;
mod telegram;
mod tools;
mod web;
mod whatsapp;

use agent::Agent;
use agent::llm::Llm;
use config::Config;
use std::io::BufRead;
use std::sync::Arc;
use std::time::Duration;
use tracing::{error, info};

/// goose-style migration commands: `chatice migrate status|up|down|create <name>`.
fn migrate(db_path: &str, key: &str, args: &[String]) -> Result<(), String> {
    use store::migrations;
    let open = || store::connect(db_path, key);
    match args.first().map(String::as_str) {
        Some("status") | None => {
            let (applied, latest) = migrations::status(&open()?)?;
            println!("{db_path}: version {applied} of {latest}");
        }
        Some("up") => println!("migrated to version {}", migrations::up(&mut open()?)?),
        Some("down") => println!("rolled back to version {}", migrations::down(&mut open()?)?),
        Some("create") => {
            let name = args[1..].join(" ");
            let path = migrations::create(std::path::Path::new("migrations"), &name)?;
            println!("created {}", path.display());
        }
        Some(other) => return Err(format!("unknown migrate command: {other}")),
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let cfg = Config::from(|k| std::env::var(k).ok());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if cfg.db_key.is_empty() {
        return Err("DB_KEY is not set: it encrypts the database and its sensitive fields".into());
    }
    auth::set_key(&cfg.db_key);
    if args.first().map(String::as_str) == Some("migrate") {
        return migrate(&cfg.db_path, &cfg.db_key, &args[1..]);
    }
    // `chatice sql [--plain] < patch.sql`: runs SQL on the database, with seal(x) and mac(x).
    // --plain opens a file that is not encrypted yet (to migrate it).
    if args.first().map(String::as_str) == Some("sql") {
        let sql = std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
        let plain = args.get(1).map(String::as_str) == Some("--plain");
        let c = store::connect(&cfg.db_path, if plain { "" } else { &cfg.db_key })?;
        store::sql_functions(&c).map_err(|e| e.to_string())?;
        return c.execute_batch(&sql).map_err(|e| e.to_string());
    }
    let _logs = logging::init(&cfg.log_dir, &cfg.env);
    let db =
        store::open(&cfg.db_path, &cfg.db_key).map_err(|e| format!("cannot open database: {e}"))?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let llm = Llm {
        base_url: cfg.ollama_base_url.clone(),
        api_key: cfg.ollama_api_key.clone(),
        model: cfg.ollama_model.clone(),
        http,
    };
    let agent = Arc::new(Agent::new(db.clone(), llm));

    // `chatice chat`: talk to the agent from the terminal, without WhatsApp.
    if args.first().map(String::as_str) == Some("chat") {
        let me = store::users::User {
            id: 0,
            username: "me".into(),
            display_name: "Me".into(),
            locale: cfg.default_locale.clone(),
            pronouns: None,
        };
        for line in std::io::stdin().lock().lines() {
            let line = line.map_err(|e| e.to_string())?;
            match agent.handle("cli", false, &me, &line).await {
                Ok(turn) => println!("> {}", turn.reply),
                Err(e) => println!("! {e}"),
            }
        }
        return Ok(());
    }

    // Without a token the Telegram inbox is dropped, so the web reports that channel as off.
    let (telegram_out, telegram_inbox) = tokio::sync::mpsc::unbounded_channel();
    if let Some(token) = cfg.telegram_token.clone() {
        let (agent, allowed) = (agent.clone(), cfg.allowed_chats.clone());
        let locale = cfg.default_locale.clone();
        tokio::spawn(telegram::run(token, agent, allowed, locale, telegram_inbox));
    }
    let link = whatsapp::link::Link::default();
    let connected = whatsapp::Connected::default();
    let (whatsapp_out, outbox) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(whatsapp::deliver(outbox, connected.clone()));
    let web = web::WebState {
        db: db.clone(),
        admin_hash: cfg
            .admin_password
            .as_deref()
            .map(|p| Arc::new(auth::hash_password(p))),
        link: link.clone(),
        whatsapp_out,
        telegram_out,
        default_locale: cfg.default_locale.clone(),
        public_url: cfg.public_url.clone(),
    };
    if web.admin_hash.is_none() {
        tracing::warn!("ADMIN_PASSWORD not set: /admin disabled");
    }
    // /api and /mcp act as the household user behind an OAuth bearer token.
    let protected = api::router(db.clone()).nest_service("/mcp", mcp::service(db, &cfg.public_url));
    let app = web::oauth::protect(protected, web.clone()).merge(web::router(web));
    let listener = tokio::net::TcpListener::bind(&cfg.bind)
        .await
        .map_err(|e| format!("cannot bind {}: {e}", cfg.bind))?;
    info!(bind = %cfg.bind, "web on /, api on /api, mcp on /mcp");
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            error!(error = %e, "http server stopped");
        }
    });
    // The bot stops when its QR codes expire unpaired or the device is logged out; restart it
    // (fresh QR on /admin/whatsapp) instead of taking the web server down with it.
    loop {
        if let Err(e) = whatsapp::run(&cfg, agent.clone(), link.clone(), connected.clone()).await {
            error!(error = %e, "whatsapp failed");
        }
        link.set(whatsapp::link::LinkState::Starting);
        tokio::time::sleep(Duration::from_secs(5)).await;
        info!("whatsapp restarting");
    }
}
