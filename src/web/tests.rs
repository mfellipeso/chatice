use super::*;
use crate::auth;
use crate::store::users::{self, NewUser, User};
use crate::store::{self, Db, contacts};
use crate::tools;
use crate::whatsapp::link::LinkState;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::json;
use tower::ServiceExt;

struct Ctx {
    app: Router,
    db: Db,
    link: Link,
    /// What the WhatsApp bot was asked to send.
    outbox: crate::chat::Inbox,
    telegram: crate::chat::Inbox,
}

fn ctx() -> Ctx {
    let db = store::open(":memory:", "").unwrap();
    let link = Link::default();
    let (whatsapp_out, outbox) = tokio::sync::mpsc::unbounded_channel();
    let (telegram_out, telegram) = tokio::sync::mpsc::unbounded_channel();
    let state = WebState {
        db: db.clone(),
        admin_hash: Some(Arc::new(auth::hash_password("admin-secret"))),
        link: link.clone(),
        whatsapp_out,
        telegram_out,
        default_locale: "pt-BR".into(),
        public_url: "http://localhost:9070".into(),
    };
    Ctx {
        app: router(state),
        db,
        link,
        outbox,
        telegram,
    }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Res {
    fn location(&self) -> &str {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }

    /// "name=value" of the session cookie, if one was set.
    fn session(&self) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with("__Host-chatice="))
            .map(|v| v.split(';').next().unwrap().to_string())
    }
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    form: Option<&str>,
    extra: &[(&str, &str)],
) -> Res {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "localhost:9070");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    if form.is_some()
        && !extra
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    {
        b = b.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    }
    for (k, v) in extra {
        b = b.header(*k, *v);
    }
    let req = b
        .body(form.map_or(Body::empty(), |f| Body::from(f.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    // Lossy, so binary assets (PNGs) can be fetched too.
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Res {
        status,
        headers,
        body,
    }
}

async fn get(app: &Router, uri: &str, cookie: Option<&str>) -> Res {
    send(app, "GET", uri, cookie, None, &[]).await
}

async fn post(app: &Router, uri: &str, cookie: Option<&str>, form: &str) -> Res {
    send(app, "POST", uri, cookie, Some(form), &[]).await
}

fn seed_user(db: &Db, username: &str, password: &str, locale: &str) -> User {
    let c = db.lock().unwrap();
    let u = users::create(
        &c,
        NewUser {
            username,
            display_name: "Ana",
            locale,
        },
    )
    .unwrap();
    users::set_password(&c, u.id, &auth::hash_password(password)).unwrap();
    contacts::set(&c, u.id, contacts::WHATSAPP, "5511987654321").unwrap();
    u
}

async fn login(app: &Router, username: &str, password: &str) -> String {
    let res = post(
        app,
        "/login",
        None,
        &format!("username={username}&password={password}"),
    )
    .await;
    assert_eq!(res.status, StatusCode::SEE_OTHER, "{}", res.body);
    res.session().expect("session cookie")
}

#[tokio::test]
async fn login_page_defaults_to_pt_br_and_negotiates_language() {
    let c = ctx();
    let pt = get(&c.app, "/login", None).await;
    assert_eq!(pt.status, StatusCode::OK);
    assert!(pt.body.contains("lang=\"pt-BR\""));
    assert!(pt.body.contains("Entrar"));
    assert!(pt.body.contains("autocomplete=\"current-password\""));
    let en = send(
        &c.app,
        "GET",
        "/login",
        None,
        None,
        &[("accept-language", "en-US,en;q=0.9")],
    )
    .await;
    assert!(en.body.contains("Sign in"));
    let forced = send(
        &c.app,
        "GET",
        "/login",
        Some("lang=pt-BR"),
        None,
        &[("accept-language", "en")],
    )
    .await;
    assert!(forced.body.contains("Entrar"));
}

#[tokio::test]
async fn language_switch_sets_a_cookie() {
    let c = ctx();
    let res = get(&c.app, "/lang/en", None).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    let cookie = res
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cookie.starts_with("lang=en"));
    let unknown = get(&c.app, "/lang/xx", None).await;
    assert_eq!(
        unknown.location(),
        "/",
        "an unknown language just goes back"
    );
    assert!(unknown.headers.get(header::SET_COOKIE).is_none());
}

#[tokio::test]
async fn pages_require_a_user_session() {
    let c = ctx();
    let res = get(&c.app, "/", None).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(res.location(), "/login");
}

#[tokio::test]
async fn login_sets_a_hardened_session_cookie() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    let res = post(&c.app, "/login", None, "username=ana&password=pw-123").await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(res.location(), "/");
    let raw = res
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    for attr in [
        "__Host-chatice=",
        "HttpOnly",
        "Secure",
        "SameSite=Strict",
        "Path=/",
    ] {
        assert!(raw.contains(attr), "{raw}");
    }
    assert!(!raw.contains("Domain"));
}

#[tokio::test]
async fn wrong_credentials_are_rejected_without_a_cookie() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    for form in [
        "username=ana&password=nope",
        "username=ghost&password=pw-123",
    ] {
        let res = post(&c.app, "/login", None, form).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
        assert!(res.session().is_none());
    }
    let res = post(&c.app, "/login", None, "username=ana&password=nope").await;
    assert!(
        res.body.contains(r#"value="ana""#),
        "the username stays filled after a wrong password"
    );
    login(&c.app, "+ANA+", "pw-123").await;
}

#[tokio::test]
async fn home_shows_open_shopping_lists_and_the_month_report() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let list = tools::call(
        &c.db,
        "shopping_lists_create",
        json!({"name": "Assai", "date": "2026-12-05"}),
    )
    .unwrap();
    for item in ["coffee", "rice"] {
        tools::call(
            &c.db,
            "shopping_items_create",
            json!({"item": item, "list_id": list["id"]}),
        )
        .unwrap();
    }
    tools::call(
        &c.db,
        "expenses_create",
        json!({"amount": 1234.5, "description": "rent", "category": "housing", "person": "Ana"}),
    )
    .unwrap();

    let card = tools::call(
        &c.db,
        "cards_create",
        json!({"name": "Nubank", "closing_day": 1}),
    )
    .unwrap();
    tools::call(
        &c.db,
        "card_charges_create",
        json!({"card_id": card["id"], "description": "lunch", "amount": 50.0}),
    )
    .unwrap();

    let due = chrono::Local::now().format("%Y-%m-28").to_string();
    tools::call(
        &c.db,
        "bills_create",
        json!({"description": "Water bill", "amount": 80.0, "due_date": due}),
    )
    .unwrap();

    let cookie = login(&c.app, "ana", "pw").await;
    let home = get(&c.app, "/", Some(&cookie)).await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(home.body.contains(r#"<a class="stat" href="/cards">"#));
    assert!(home.body.contains("Nubank"), "cards pane lists the cards");
    assert!(
        home.body.contains(r#"class="flow""#),
        "where the money goes"
    );
    assert!(
        home.body.contains(r#"class="history""#),
        "last months chart"
    );
    assert!(
        home.body.contains("Water bill"),
        "agenda lists this month's bills"
    );
    let prev = chrono::Local::now()
        .date_naive()
        .checked_sub_months(chrono::Months::new(1))
        .unwrap()
        .format("%Y-%m")
        .to_string();
    assert!(home.body.contains(&format!(r#"href="/?month={prev}""#)));
    let old = get(&c.app, &format!("/?month={prev}"), Some(&cookie)).await;
    assert_eq!(old.status, StatusCode::OK);
    assert!(home.body.contains(r#"<a class="stat" href="/shopping">"#));
    assert!(home.body.contains("lang=\"en\""));
    assert!(home.body.contains("Assai"));
    assert!(
        home.body
            .contains(&format!(r#"href="/shopping/{}""#, list["id"]))
    );
    assert!(home.body.contains(r#"href="/shopping""#));
    assert!(
        !home.body.contains(r#"action="/shopping""#),
        "the shopping UI is display-only"
    );
    assert!(home.body.contains("R$ 1,234.50"));
    assert!(home.body.contains("housing"));
}

#[tokio::test]
async fn shopping_pages_list_the_lists_and_show_one_list() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let old = tools::call(
        &c.db,
        "shopping_lists_create",
        json!({"name": "Old trip", "date": "2026-11-01"}),
    )
    .unwrap();
    tools::call(
        &c.db,
        "shopping_lists_update",
        json!({"id": old["id"], "set": {"done": true}}),
    )
    .unwrap();
    let list = tools::call(
        &c.db,
        "shopping_lists_create",
        json!({"name": "Assai", "date": "2026-12-05"}),
    )
    .unwrap();
    for (item, status, price) in [
        ("coffee", "bought", Some(12.9)),
        ("rice", "pending", None),
        ("candy", "ignored", None),
    ] {
        let i = tools::call(
            &c.db,
            "shopping_items_create",
            json!({"item": item, "list_id": list["id"], "price": price, "qty": "2 kg"}),
        )
        .unwrap();
        tools::call(
            &c.db,
            "shopping_items_update",
            json!({"id": i["id"], "set": {"status": status}}),
        )
        .unwrap();
    }
    let cookie = login(&c.app, "ana", "pw").await;

    let index = get(&c.app, "/shopping", Some(&cookie)).await;
    assert_eq!(index.status, StatusCode::OK);
    let new_pos = index.body.find("Assai").unwrap();
    let old_pos = index.body.find("Old trip").unwrap();
    assert!(new_pos < old_pos, "newest list first");
    assert!(
        index.body.contains(r#"<tr class="done""#),
        "finished lists are struck through"
    );
    assert!(
        index.body.contains("1/2"),
        "bought out of items, ignored excluded"
    );
    assert_eq!(
        index.body.matches(r#"class="check checked""#).count(),
        1,
        "a checked box marks the finished list"
    );
    assert!(
        index.body.contains(&format!(
            r#"<a class="open-btn" href="/shopping/{}""#,
            list["id"]
        )),
        "an open button next to the name leads to the list"
    );
    assert!(
        index.body.contains(r#"data-field="name""#),
        "list names are edited in place"
    );

    assert!(
        index.body.contains(
            r#"<nav class="eyebrow crumbs" aria-label="Breadcrumb"><a href="/">home</a>"#
        ),
        "breadcrumb leads back home"
    );

    let page = get(&c.app, &format!("/shopping/{}", list["id"]), Some(&cookie)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains(r#"<a href="/">home</a><a href="/shopping">Shopping lists</a>"#),
        "breadcrumb: home > lists > this list"
    );
    assert!(page.body.contains("coffee") && page.body.contains("2 kg"));
    assert!(page.body.contains("R$ 12.90"));
    assert!(page.body.contains(r#"class="check checked""#));
    assert!(
        !page.body.contains(r#"class="tag""#),
        "no ignored tag: unchecked items of a finished list are the ignored ones"
    );
    assert!(
        page.body.contains(r#"data-method="PATCH""#),
        "items can be checked and edited"
    );

    assert_eq!(
        get(&c.app, "/shopping/999", Some(&cookie)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&c.app, "/shopping", None).await.location(), "/login");
}

#[tokio::test]
async fn profile_updates_name_phones_and_language() {
    let mut c = ctx();
    let u = seed_user(&c.db, "ana", "pw", "pt-BR");
    let cookie = login(&c.app, "ana", "pw").await;
    let page = get(&c.app, "/profile", Some(&cookie)).await;
    assert!(page.body.contains("+55 (11) 98765-4321"));
    let res = post(
        &c.app,
        "/profile",
        Some(&cookie),
        "display_name=Aninha&whatsapp=%2B55+11+91234-5678&telegram=5511955554444&locale=en&pronouns=they",
    )
    .await;
    assert_eq!(res.location(), "/profile?saved=profile");
    assert!(
        get(&c.app, "/profile?saved=profile", Some(&cookie))
            .await
            .body
            .contains(r#"role="status""#),
        "saving says so"
    );
    let saved = users::get(&c.db.lock().unwrap(), u.id).unwrap().unwrap();
    assert_eq!(saved.display_name, "Aninha");
    assert_eq!(saved.pronouns.as_deref(), Some("they"));
    assert_eq!(saved.locale, "en");
    let page = get(&c.app, "/profile", Some(&cookie)).await.body;
    assert!(
        page.contains(r#"<option value="they" selected>"#),
        "the pronoun select shows the saved choice"
    );
    assert!(page.contains("lang=\"en\""));
    assert!(
        page.contains(r#"value="+55 (11) 91234-5678""#)
            && page.contains(r#"value="+55 (11) 95555-4444""#)
    );

    assert!(c.outbox.try_recv().is_err(), "saving sends no code");
    assert_eq!(
        page.matches(r#"formaction="/profile/verify""#).count(),
        2,
        "a Verify button per phone"
    );

    // Verify saves the typed phone and sends the code there.
    let verify = |channel: &str, phone: &str| {
        format!("display_name=Aninha&whatsapp={phone}&telegram={phone}&locale=en&channel={channel}")
    };
    let res = post(
        &c.app,
        "/profile/verify",
        Some(&cookie),
        &verify("whatsapp", "5511912340000"),
    )
    .await;
    assert_eq!(res.location(), "/profile?saved=code_sent");
    let sent = c.outbox.try_recv().expect("a code for WhatsApp");
    assert_eq!(sent.to, "5511912340000");
    let code: String = sent.text.chars().filter(char::is_ascii_digit).collect();
    assert_eq!(code.len(), 6, "{}", sent.text);
    let page = get(&c.app, "/profile", Some(&cookie)).await.body;
    let at = |s: &str| page.find(s).unwrap_or_else(|| panic!("{s} missing"));
    assert!(
        at(r#"id="whatsapp""#) < at(r#"id="code-whatsapp""#)
            && at(r#"id="code-whatsapp""#) < at(r#"id="telegram""#),
        "asks for the code right below its phone"
    );
    assert!(
        page.contains(r#"value="+55 (11) 91234-0000""#),
        "formatted phone"
    );
    let res = post(
        &c.app,
        "/profile/verify",
        Some(&cookie),
        &verify("whatsapp", "5511912340000"),
    )
    .await;
    assert_eq!(
        res.location(),
        "/profile?saved=code_wait",
        "one code a minute"
    );

    let wrong = if code == "000000" { "111111" } else { "000000" };
    let res = post(
        &c.app,
        "/profile/confirm",
        Some(&cookie),
        &format!("channel=whatsapp&code={wrong}"),
    )
    .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert!(res.body.contains(&crate::i18n::t("en", "profile.bad_code")));
    let res = post(
        &c.app,
        "/profile/confirm",
        Some(&cookie),
        &format!("channel=whatsapp&code={code}"),
    )
    .await;
    assert_eq!(res.location(), "/profile?saved=confirmed");
    {
        let db = c.db.lock().unwrap();
        assert_eq!(
            contacts::user(&db, contacts::WHATSAPP, "5511912340000").unwrap(),
            Some(saved.clone())
        );
    }
    let page = get(&c.app, "/profile", Some(&cookie)).await.body;
    assert_eq!(
        page.matches(r#"formaction="/profile/verify""#).count(),
        1,
        "confirmed phones need no button"
    );

    // Telegram needs the phone shared with the bot first, then the code goes to that chat.
    let res = post(
        &c.app,
        "/profile/verify",
        Some(&cookie),
        &verify("telegram", "5511955554444"),
    )
    .await;
    assert_eq!(res.location(), "/profile?saved=telegram_share");
    assert!(
        get(&c.app, "/profile", Some(&cookie))
            .await
            .body
            .contains(r#"value="+55 (11) 95555-4444""#),
        "the typed phone is kept"
    );
    contacts::share_telegram(&c.db.lock().unwrap(), "+5511955554444", "777").unwrap();
    let res = post(
        &c.app,
        "/profile/verify",
        Some(&cookie),
        &verify("telegram", "5511955554444"),
    )
    .await;
    assert_eq!(res.location(), "/profile?saved=code_sent");
    assert_eq!(c.telegram.try_recv().unwrap().to, "777");

    for (bad, says) in [
        (
            "display_name=+++&whatsapp=&locale=en",
            "profile.name_required",
        ),
        ("display_name=Ana&whatsapp=abc&locale=en", "admin.bad_phone"),
    ] {
        let res = post(&c.app, "/profile", Some(&cookie), bad).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{bad}");
        assert!(
            res.body.contains(&crate::i18n::t("en", says)),
            "{bad}: {says}"
        );
    }
}

#[tokio::test]
async fn password_change_requires_the_current_password() {
    let c = ctx();
    seed_user(&c.db, "ana", "old-pw", "en");
    let cookie = login(&c.app, "ana", "old-pw").await;
    let bad = post(
        &c.app,
        "/profile/password",
        Some(&cookie),
        "current=nope&new=new-pw-1&confirm=new-pw-1",
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNAUTHORIZED);
    let pane = bad.body.find(r#"action="/profile/password""#).unwrap();
    let password_pane = &bad.body[bad.body.rfind("pane-title").unwrap()..pane];
    assert!(
        password_pane.contains(r#"role="alert""#)
            && bad.body.matches(r#"role="alert""#).count() == 1,
        "the error sits in the password pane"
    );
    let typo = post(
        &c.app,
        "/profile/password",
        Some(&cookie),
        "current=old-pw&new=new-pw-1&confirm=new-pw-2",
    )
    .await;
    assert_eq!(typo.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        typo.body
            .contains(&crate::i18n::t("en", "profile.password_mismatch")),
        "says the two passwords differ"
    );
    let other = login(&c.app, "ana", "old-pw").await;
    let ok = post(
        &c.app,
        "/profile/password",
        Some(&cookie),
        "current=old-pw&new=new-pw-1&confirm=new-pw-1",
    )
    .await;
    assert_eq!(ok.location(), "/profile?saved=password");
    assert_eq!(
        get(&c.app, "/", Some(&other)).await.location(),
        "/login",
        "other sessions end with the old password"
    );
    assert_eq!(get(&c.app, "/", Some(&cookie)).await.status, StatusCode::OK);
    login(&c.app, "ana", "new-pw-1").await;
}

#[tokio::test]
async fn logout_kills_the_session() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "pt-BR");
    let cookie = login(&c.app, "ana", "pw").await;
    let res = post(&c.app, "/logout", Some(&cookie), "").await;
    assert_eq!(res.location(), "/login");
    assert_eq!(get(&c.app, "/", Some(&cookie)).await.location(), "/login");
}

#[tokio::test]
async fn cross_site_posts_are_forbidden() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "pt-BR");
    let cookie = login(&c.app, "ana", "pw").await;
    for h in [
        ("origin", "https://evil.example"),
        ("sec-fetch-site", "cross-site"),
    ] {
        let res = send(&c.app, "POST", "/logout", Some(&cookie), Some(""), &[h]).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{h:?}");
    }
    let same = send(
        &c.app,
        "POST",
        "/logout",
        Some(&cookie),
        Some(""),
        &[("origin", "http://localhost:9070")],
    )
    .await;
    assert_eq!(same.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn admin_logs_in_with_the_env_password_and_creates_users() {
    let mut c = ctx();
    let page = get(&c.app, "/admin", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("name=\"password\""));
    assert!(
        !page.body.contains("name=\"username\""),
        "admin has no username"
    );

    assert_eq!(
        post(&c.app, "/admin/login", None, "password=wrong")
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let res = post(&c.app, "/admin/login", None, "password=admin-secret").await;
    assert_eq!(res.location(), "/admin");
    let admin = res.session().unwrap();

    let created = post(
        &c.app,
        "/admin/users",
        Some(&admin),
        "username=bob&display_name=Bob&whatsapp=5511911112222&telegram=&locale=en&pronouns=he&password=bob-pw-1&confirm=bob-pw-1",
    )
    .await;
    assert_eq!(created.status, StatusCode::SEE_OTHER);
    assert!(
        get(&c.app, "/admin", Some(&admin))
            .await
            .body
            .contains("+55 (11) 91111-2222")
    );
    login(&c.app, "bob", "bob-pw-1").await;
    let bob = users::credentials(&c.db.lock().unwrap(), "bob")
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(bob.pronouns.as_deref(), Some("he"));
    assert!(
        c.outbox.try_recv().is_err(),
        "codes go out from the user's Verify button"
    );

    // A bad phone creates nothing, so the same username works once fixed.
    let form = |phone: &str| {
        format!(
            "username=dora&display_name=Dora&whatsapp={phone}&locale=en&password=dora-pw-1&confirm=dora-pw-1"
        )
    };
    let bad = post(&c.app, "/admin/users", Some(&admin), &form("abc")).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let good = post(&c.app, "/admin/users", Some(&admin), &form("5511922223333")).await;
    assert_eq!(good.status, StatusCode::SEE_OTHER, "{}", good.body);

    let typo = post(
        &c.app,
        "/admin/users",
        Some(&admin),
        "username=carl&display_name=Carl&whatsapp=&locale=en&password=carl-pw-1&confirm=carl-pw-2",
    )
    .await;
    assert_eq!(typo.status, StatusCode::BAD_REQUEST);
    assert!(
        ["en", "pt-BR"].iter().any(|l| typo
            .body
            .contains(&crate::i18n::t(l, "admin.password_mismatch"))),
        "says the two passwords differ"
    );

    let dup = post(
        &c.app,
        "/admin/users",
        Some(&admin),
        "username=bob&display_name=B&whatsapp=&locale=en&password=x1234567&confirm=x1234567",
    )
    .await;
    assert_eq!(dup.status, StatusCode::BAD_REQUEST);
    assert!(
        ["en", "pt-BR"].iter().any(|l| dup
            .body
            .contains(&crate::i18n::t(l, "admin.username_taken"))),
        "says the username is taken"
    );
    assert!(
        get(&c.app, "/admin", Some(&admin))
            .await
            .body
            .contains(r#"<option value="pt-BR" selected>"#),
        "new users default to pt-BR"
    );
}

#[tokio::test]
async fn admin_deletes_users_and_their_sessions() {
    let c = ctx();
    let ana = seed_user(&c.db, "ana", "ana-pw-123", "en");
    let session = login(&c.app, "ana", "ana-pw-123").await;
    let admin = post(&c.app, "/admin/login", None, "password=admin-secret")
        .await
        .session()
        .unwrap();
    let url = format!("/admin/users/{}", ana.id);
    let page = get(&c.app, "/admin", Some(&admin)).await;
    assert!(
        page.body
            .contains(&format!("action=\"{url}\" data-method=\"DELETE\""))
    );

    let by_user = send(&c.app, "DELETE", &url, Some(&session), None, &[]).await;
    assert_eq!(
        by_user.status,
        StatusCode::FORBIDDEN,
        "only the admin deletes users"
    );
    let done = send(&c.app, "DELETE", &url, Some(&admin), None, &[]).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    assert!(users::get(&c.db.lock().unwrap(), ana.id).unwrap().is_none());
    assert_eq!(
        get(&c.app, "/", Some(&session)).await.status,
        StatusCode::SEE_OTHER,
        "signed out"
    );
    let again = send(&c.app, "DELETE", &url, Some(&admin), None, &[]).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn admin_offers_telegram_bot_photos_to_download() {
    let c = ctx();
    let admin = post(&c.app, "/admin/login", None, "password=admin-secret")
        .await
        .session()
        .unwrap();
    let page = get(&c.app, "/admin", Some(&admin)).await.body;
    for name in ["bot-light", "bot-dark", "bot-green"] {
        let href = format!(r#"href="/static/{name}.png" download="chatice-{name}.png""#);
        assert!(page.contains(&href), "{name}");
        let png = get(&c.app, &format!("/static/{name}.png"), None).await;
        assert_eq!(png.headers[header::CONTENT_TYPE], "image/png");
    }
}

#[tokio::test]
async fn admin_and_user_sessions_do_not_mix() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "pt-BR");
    let user = login(&c.app, "ana", "pw").await;
    let admin = post(&c.app, "/admin/login", None, "password=admin-secret")
        .await
        .session()
        .unwrap();
    // A user session sees the admin login, not the admin page.
    assert!(
        !get(&c.app, "/admin", Some(&user))
            .await
            .body
            .contains("5511987654321")
    );
    assert_eq!(
        post(
            &c.app,
            "/admin/users",
            Some(&user),
            "username=x&display_name=x&whatsapp=&locale=en&password=x&confirm=x"
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    // An admin session is not a household user.
    assert_eq!(get(&c.app, "/", Some(&admin)).await.location(), "/login");
}

#[tokio::test]
async fn whatsapp_page_shows_qr_or_connection_state_to_admin_only() {
    let c = ctx();
    let admin = post(&c.app, "/admin/login", None, "password=admin-secret")
        .await
        .session()
        .unwrap();
    assert_eq!(
        get(&c.app, "/admin/whatsapp", None).await.location(),
        "/admin"
    );
    c.link.set(LinkState::Qr("2@abc,def".into()));
    let qr = get(&c.app, "/admin/whatsapp", Some(&admin)).await;
    assert!(qr.body.contains("class=\"qr\""));
    assert!(qr.body.contains("http-equiv=\"refresh\""));
    c.link.set(LinkState::Connected);
    let ok = get(&c.app, "/admin/whatsapp", Some(&admin)).await;
    assert!(!ok.body.contains("class=\"qr\""));
    assert!(!ok.body.contains("http-equiv=\"refresh\""));
    assert!(ok.body.contains("Conectado"));
}

#[tokio::test]
async fn logo_is_served_and_used_as_favicon() {
    let c = ctx();
    let res = get(&c.app, "/static/logo.svg", None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.headers.get(header::CONTENT_TYPE).unwrap(),
        "image/svg+xml"
    );
    assert!(res.body.contains("<svg"));
    assert!(
        res.body.contains("prefers-color-scheme:dark"),
        "the favicon follows the system theme"
    );
    let page = get(&c.app, "/login", None).await;
    assert!(page.body.contains(r#"class="logo""#));
    assert!(
        page.body.contains("<b>chat</b>ice"),
        "the wordmark highlights chat"
    );
}

/// GET returning status, content type and raw bytes (icons are not UTF-8).
async fn get_bytes(app: &Router, uri: &str) -> (StatusCode, String, Vec<u8>) {
    let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let kind = res.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .to_string();
    let status = res.status();
    let body = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, kind, body)
}

#[tokio::test]
async fn site_is_installable_on_phones() {
    let c = ctx();
    let res = get(&c.app, "/static/manifest.webmanifest", None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.headers.get(header::CONTENT_TYPE).unwrap(),
        "application/manifest+json"
    );
    let m: serde_json::Value = serde_json::from_str(&res.body).unwrap();
    assert_eq!(m["name"], "chatice");
    assert_eq!(m["short_name"], "chatice");
    assert_eq!(m["start_url"], "/");
    assert_eq!(m["display"], "standalone");
    let icons = m["icons"].as_array().unwrap();
    assert!(
        icons
            .iter()
            .any(|i| i["sizes"] == "512x512" && i["purpose"] == "maskable")
    );
    let mut pngs: Vec<String> = icons
        .iter()
        .map(|i| i["src"].as_str().unwrap().to_string())
        .collect();
    pngs.extend([
        "/static/apple-touch-icon.png".into(),
        "/static/icon-32.png".into(),
    ]);
    for src in pngs {
        let (status, kind, body) = get_bytes(&c.app, &src).await;
        assert_eq!(status, StatusCode::OK, "{src}");
        assert_eq!(kind, "image/png", "{src}");
        assert!(body.starts_with(b"\x89PNG"), "{src}");
    }
    let (status, kind, body) = get_bytes(&c.app, "/static/favicon.svg").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kind, "image/svg+xml");
    assert!(String::from_utf8(body).unwrap().contains("<circle"));

    let page = get(&c.app, "/login", None).await;
    for tag in [
        r#"<link rel="manifest" href="/static/manifest.webmanifest?v="#,
        r#"<link rel="icon" href="/static/favicon.svg?v="#,
        r#"<link rel="icon" href="/static/icon-32.png?v="#,
        r#"<link rel="apple-touch-icon" href="/static/apple-touch-icon.png?v="#,
        r##"<meta name="theme-color" content="#2f6b4f">"##,
        r#"<meta name="apple-mobile-web-app-capable" content="yes">"#,
        r#"<meta name="apple-mobile-web-app-title" content="chatice">"#,
    ] {
        assert!(page.body.contains(tag), "missing {tag}");
    }
}

#[tokio::test]
async fn static_files_are_versioned_and_cached_for_good() {
    let c = ctx();
    let page = get(&c.app, "/login", None).await;
    let v = page
        .body
        .split("/static/app.css?v=")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("versioned stylesheet link")
        .to_string();
    assert!(!v.is_empty());
    for tag in [
        format!(r#"<script src="/static/app.js?v={v}" defer></script>"#),
        format!(
            r#"<link rel="preload" href="/static/logo.svg?v={v}" as="image" fetchpriority="high" crossorigin>"#
        ),
        format!("--logo: url(/static/logo.svg?v={v})"),
    ] {
        assert!(page.body.contains(&tag), "missing {tag}");
    }
    let versioned = get(&c.app, &format!("/static/logo.svg?v={v}"), None).await;
    assert_eq!(
        versioned.headers.get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let bare = get(&c.app, "/static/manifest.webmanifest", None).await;
    assert_eq!(bare.headers.get(header::CACHE_CONTROL).unwrap(), "no-cache");
    let css = get(&c.app, "/static/app.css", None).await;
    assert!(css.body.contains("mask: var(--logo)"));
    assert!(
        !css.body.contains("url(/static/logo.svg)"),
        "unversioned logo would refetch"
    );
}

#[tokio::test]
async fn ui_uses_the_system_fonts_without_a_font_cdn() {
    let c = ctx();
    let page = get(&c.app, "/login", None).await;
    assert!(!page.body.contains("fonts.googleapis.com"));
    let css = get(&c.app, "/static/app.css", None).await;
    assert!(css.body.contains("--sans: -apple-system"));
    assert!(
        !css.body.contains("--serif"),
        "one family: SF Pro everywhere"
    );
}

#[tokio::test]
async fn stylesheet_is_served() {
    let c = ctx();
    let res = get(&c.app, "/static/app.css", None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(
        res.headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    assert!(res.body.contains("color-scheme"));
    assert!(
        res.body.contains(".frame::after"),
        "the cat watermark sits inside the frame"
    );
}

// ---------- OAuth (MCP and API access as a household user) ----------

const CB: &str = "https://client.example/cb";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn challenge(verifier: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()))
}

fn protected(c: &Ctx) -> Router {
    let state = WebState {
        db: c.db.clone(),
        admin_hash: None,
        link: c.link.clone(),
        whatsapp_out: tokio::sync::mpsc::unbounded_channel().0,
        telegram_out: tokio::sync::mpsc::unbounded_channel().0,
        default_locale: "pt-BR".into(),
        public_url: "http://localhost:9070".into(),
    };
    oauth::protect(
        Router::new().route(
            "/api/whoami",
            axum::routing::get(|axum::Extension(u): axum::Extension<User>| async move {
                u.display_name
            }),
        ),
        state,
    )
}

fn json_of(res: &Res) -> serde_json::Value {
    serde_json::from_str(&res.body).unwrap_or_else(|_| panic!("not json: {}", res.body))
}

async fn register(app: &Router) -> String {
    let res = send(
        app,
        "POST",
        "/oauth/register",
        None,
        Some(&json!({"client_name": "My GPT", "redirect_uris": [CB]}).to_string()),
        &[
            ("content-type", "application/json"),
            ("origin", "https://client.example"),
        ],
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    json_of(&res)["client_id"].as_str().unwrap().to_string()
}

fn authorize_query(client_id: &str) -> String {
    format!(
        "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&state=xyz",
        "https%3A%2F%2Fclient.example%2Fcb",
        challenge(VERIFIER)
    )
}

/// Runs register -> authorize (consent) and returns (client_id, code).
async fn authorized_code(c: &Ctx, cookie: &str) -> (String, String) {
    let client_id = register(&c.app).await;
    let consent = get(&c.app, &authorize_query(&client_id), Some(cookie)).await;
    assert_eq!(consent.status, StatusCode::OK, "{}", consent.body);
    assert!(consent.body.contains("My GPT"));
    let form = authorize_query(&client_id).replace("/oauth/authorize?", "") + "&decision=approve";
    let res = post(&c.app, "/oauth/authorize", Some(cookie), &form).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER, "{}", res.body);
    let loc = res.location().to_string();
    assert!(loc.starts_with(&format!("{CB}?")), "{loc}");
    assert!(loc.contains("state=xyz"), "{loc}");
    let code = loc
        .split("code=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    (client_id, code)
}

async fn token(app: &Router, form: &str) -> Res {
    send(
        app,
        "POST",
        "/oauth/token",
        None,
        Some(form),
        &[("origin", "https://client.example")],
    )
    .await
}

#[tokio::test]
async fn publishes_oauth_metadata() {
    let c = ctx();
    let prm = json_of(&get(&c.app, "/.well-known/oauth-protected-resource", None).await);
    assert_eq!(prm["resource"], "http://localhost:9070/mcp");
    assert_eq!(prm["authorization_servers"][0], "http://localhost:9070");
    let prm_mcp = get(&c.app, "/.well-known/oauth-protected-resource/mcp", None).await;
    assert_eq!(prm_mcp.status, StatusCode::OK);
    let asm = json_of(&get(&c.app, "/.well-known/oauth-authorization-server", None).await);
    assert_eq!(asm["issuer"], "http://localhost:9070");
    assert_eq!(
        asm["authorization_endpoint"],
        "http://localhost:9070/oauth/authorize"
    );
    assert_eq!(asm["token_endpoint"], "http://localhost:9070/oauth/token");
    assert_eq!(
        asm["registration_endpoint"],
        "http://localhost:9070/oauth/register"
    );
    assert_eq!(asm["code_challenge_methods_supported"], json!(["S256"]));
}

#[tokio::test]
async fn protected_routes_demand_a_bearer_token() {
    let c = ctx();
    let res = get(&protected(&c), "/api/whoami", None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let challenge = res
        .headers
        .get(header::WWW_AUTHENTICATE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        challenge.contains(
            "resource_metadata=\"http://localhost:9070/.well-known/oauth-protected-resource\""
        ),
        "{challenge}"
    );
    let bad = send(
        &protected(&c),
        "GET",
        "/api/whoami",
        None,
        None,
        &[("authorization", "Bearer nope")],
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn full_authorization_code_flow_with_pkce_acts_as_the_user() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    // Not signed in: authorize sends the user to the login page and back.
    let client_id = register(&c.app).await;
    let q = authorize_query(&client_id);
    let res = get(&c.app, &q, None).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert!(
        res.location().starts_with("/login?next="),
        "{}",
        res.location()
    );
    let next = res
        .location()
        .trim_start_matches("/login?next=")
        .to_string();
    let login = post(
        &c.app,
        "/login",
        None,
        &format!("username=ana&password=pw-123&next={next}"),
    )
    .await;
    assert_eq!(login.location(), q);
    let cookie = login.session().unwrap();

    let (client_id, code) = authorized_code(&c, &cookie).await;
    let form = format!(
        "grant_type=authorization_code&code={code}&redirect_uri=https%3A%2F%2Fclient.example%2Fcb&client_id={client_id}&code_verifier={VERIFIER}"
    );
    let res = token(&c.app, &form).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
    let t = json_of(&res);
    assert_eq!(t["token_type"], "Bearer");
    let access = t["access_token"].as_str().unwrap().to_string();
    let refresh = t["refresh_token"].as_str().unwrap().to_string();

    let me = send(
        &protected(&c),
        "GET",
        "/api/whoami",
        None,
        None,
        &[("authorization", &format!("Bearer {access}"))],
    )
    .await;
    assert_eq!((me.status, me.body.as_str()), (StatusCode::OK, "Ana"));

    // Codes are single use.
    assert_eq!(
        json_of(&token(&c.app, &form).await)["error"],
        "invalid_grant"
    );

    // Refresh rotates the token.
    let res = token(
        &c.app,
        &format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}"),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert!(json_of(&res)["access_token"].is_string());
    let again = token(
        &c.app,
        &format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}"),
    )
    .await;
    assert_eq!(json_of(&again)["error"], "invalid_grant");
}

#[tokio::test]
async fn wrong_pkce_verifier_is_rejected() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    let cookie = login(&c.app, "ana", "pw-123").await;
    let (client_id, code) = authorized_code(&c, &cookie).await;
    let res = token(&c.app, &format!("grant_type=authorization_code&code={code}&redirect_uri=https%3A%2F%2Fclient.example%2Fcb&client_id={client_id}&code_verifier=wrong-wrong-wrong-wrong-wrong-wrong-wrong-wr")).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(json_of(&res)["error"], "invalid_grant");
}

#[tokio::test]
async fn denying_consent_redirects_with_access_denied() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    let cookie = login(&c.app, "ana", "pw-123").await;
    let client_id = register(&c.app).await;
    let form = authorize_query(&client_id).replace("/oauth/authorize?", "") + "&decision=deny";
    let res = post(&c.app, "/oauth/authorize", Some(&cookie), &form).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(
        res.location(),
        format!("{CB}?error=access_denied&state=xyz")
    );
}

#[tokio::test]
async fn authorize_rejects_unknown_redirects_and_missing_pkce() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    let cookie = login(&c.app, "ana", "pw-123").await;
    let client_id = register(&c.app).await;
    let q = authorize_query(&client_id);
    for bad in [
        q.replace("client.example%2Fcb", "evil.example%2Fcb"),
        q.replace(
            "&code_challenge_method=S256",
            "&code_challenge_method=plain",
        ),
        q.replace(&format!("&code_challenge={}", challenge(VERIFIER)), ""),
        q.replace(&client_id, "unknown"),
    ] {
        let res = get(&c.app, &bad, Some(&cookie)).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn registration_rejects_insecure_redirect_uris() {
    let c = ctx();
    for uri in ["http://evil.example/cb", "javascript:alert(1)", "not a uri"] {
        let res = send(
            &c.app,
            "POST",
            "/oauth/register",
            None,
            Some(&json!({"redirect_uris": [uri]}).to_string()),
            &[("content-type", "application/json")],
        )
        .await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{uri}");
    }
    let ok = send(
        &c.app,
        "POST",
        "/oauth/register",
        None,
        Some(&json!({"redirect_uris": ["http://127.0.0.1:5555/cb"]}).to_string()),
        &[("content-type", "application/json")],
    )
    .await;
    assert_eq!(
        ok.status,
        StatusCode::CREATED,
        "loopback is allowed for native clients"
    );
}

#[tokio::test]
async fn login_next_only_accepts_local_paths() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    for next in ["https%3A%2F%2Fevil.example", "%2F%2Fevil.example"] {
        let res = post(
            &c.app,
            "/login",
            None,
            &format!("username=ana&password=pw-123&next={next}"),
        )
        .await;
        assert_eq!(res.location(), "/");
    }
}

#[tokio::test]
async fn plain_http_on_a_non_local_host_uses_a_non_secure_cookie_that_still_works() {
    let db = store::open(":memory:", "").unwrap();
    let app = router(WebState {
        db: db.clone(),
        admin_hash: None,
        link: Link::default(),
        whatsapp_out: tokio::sync::mpsc::unbounded_channel().0,
        telegram_out: tokio::sync::mpsc::unbounded_channel().0,
        default_locale: "pt-BR".into(),
        public_url: "http://workbox.example:9070".into(),
    });
    seed_user(&db, "ana", "pw-123", "pt-BR");
    let res = post(&app, "/login", None, "username=ana&password=pw-123").await;
    let raw = res
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(raw.starts_with("chatice="), "{raw}");
    assert!(
        !raw.contains("Secure") && raw.contains("HttpOnly") && raw.contains("SameSite=Strict"),
        "{raw}"
    );
    let cookie = raw.split(';').next().unwrap().to_string();
    assert_eq!(get(&app, "/", Some(&cookie)).await.status, StatusCode::OK);
    // The secure cookie name is not accepted on this deployment, and vice versa.
    let logout = post(&app, "/logout", Some(&cookie), "").await;
    assert!(
        logout
            .headers
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("chatice=;")
    );
}

#[tokio::test]
async fn every_page_has_language_and_theme_controls() {
    let c = ctx();
    let page = get(&c.app, "/login", None).await;
    assert!(
        page.body
            .contains(r#"<meta name="color-scheme" content="light dark">"#),
        "follows the system by default"
    );
    assert!(
        page.body.contains(r#"href="/lang/en""#) && page.body.contains(r#"href="/lang/pt-BR""#)
    );
    assert!(
        page.body.contains(r#"aria-current="true""#),
        "the active language is marked"
    );
    assert!(page.body.contains("theme-toggle"));
    let js = get(&c.app, "/static/app.js", None).await;
    assert_eq!(js.status, StatusCode::OK);
    assert!(
        js.headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
}

#[tokio::test]
async fn language_switch_updates_a_signed_in_users_locale_and_goes_back() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw-123", "pt-BR");
    let cookie = login(&c.app, "ana", "pw-123").await;
    let res = send(
        &c.app,
        "GET",
        "/lang/en",
        Some(&cookie),
        None,
        &[("referer", "http://localhost:9070/profile")],
    )
    .await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(res.location(), "/profile");
    let user = users::get(&c.db.lock().unwrap(), 1).unwrap().unwrap();
    assert_eq!(user.locale, "en");
    assert!(
        get(&c.app, "/", Some(&cookie))
            .await
            .body
            .contains("lang=\"en\"")
    );
    // A foreign referer only contributes its path.
    let res = send(
        &c.app,
        "GET",
        "/lang/pt-BR",
        Some(&cookie),
        None,
        &[("referer", "https://evil.example//x")],
    )
    .await;
    assert_eq!(res.location(), "/");
}

#[tokio::test]
async fn shopping_writes_are_json_rest_with_errors() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    let json = [("content-type", "application/json")];
    let call =
        |method: &'static str, path: String, body: Option<&'static str>, cookie: Option<String>| {
            let app = c.app.clone();
            async move { send(&app, method, &path, cookie.as_deref(), body, &json).await }
        };

    let out = call(
        "POST",
        "/shopping".into(),
        Some(r#"{"name":"Assai"}"#),
        None,
    )
    .await;
    assert_eq!(out.status, StatusCode::UNAUTHORIZED);
    assert!(out.body.contains("errors"));

    let made = call(
        "POST",
        "/shopping".into(),
        Some(r#"{"name":"Assai","date":""}"#),
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let list: serde_json::Value = serde_json::from_str(&made.body).unwrap();
    let id = list["data"]["id"].as_i64().unwrap();
    assert_eq!(made.location(), format!("/shopping/{id}"));

    let item = call(
        "POST",
        format!("/shopping/{id}/items"),
        Some(r#"{"item":"coffee","price":"12,90"}"#),
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(item.status, StatusCode::CREATED);
    let item: serde_json::Value = serde_json::from_str(&item.body).unwrap();
    assert_eq!(item["data"]["price"], 12.9);
    let item_id = item["data"]["id"].as_i64().unwrap();

    let checked = call(
        "PATCH",
        format!("/shopping/{id}/items/{item_id}"),
        Some(r#"{"status":"bought"}"#),
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(checked.status, StatusCode::OK);
    assert!(checked.body.contains(r#""status":"bought""#));

    let bad = call(
        "PATCH",
        format!("/shopping/{id}/items/{item_id}"),
        Some(r#"{"price":"lots"}"#),
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad.body.contains(r#""errors""#));
    let broken = call(
        "PATCH",
        format!("/shopping/{id}"),
        Some("{nope"),
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(broken.status, StatusCode::BAD_REQUEST);

    let done = call(
        "PATCH",
        format!("/shopping/{id}"),
        Some(r#"{"done":true}"#),
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK);
    assert!(done.body.contains(r#""done":true"#));

    let gone = call(
        "DELETE",
        format!("/shopping/{id}/items/{item_id}"),
        None,
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let gone = call(
        "DELETE",
        format!("/shopping/{id}"),
        None,
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let missing = call("DELETE", format!("/shopping/{id}"), None, Some(cookie)).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn cards_are_registered_with_their_charges() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    let json = [("content-type", "application/json")];
    let send_json = |method: &'static str, path: String, body: &'static str| {
        let app = c.app.clone();
        let cookie = cookie.clone();
        async move { send(&app, method, &path, Some(&cookie), Some(body), &json).await }
    };

    let made = send_json(
        "POST",
        "/cards".into(),
        r#"{"name":"Nubank","last4":"1234","credit_limit":"5.000,00","closing_day":"2"}"#,
    )
    .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let card: serde_json::Value = serde_json::from_str(&made.body).unwrap();
    let id = card["data"]["id"].as_i64().unwrap();
    assert_eq!(made.location(), format!("/cards/{id}"));
    assert_eq!(card["data"]["credit_limit"], 5000.0);

    let charge = send_json(
        "POST",
        format!("/cards/{id}/charges"),
        // Bought on the 1st, before closing on the 2nd: this month's bill.
        Box::leak(
            format!(
                r#"{{"description":"TV","amount":"1.000,00","installments":"10x","date":"{}-01"}}"#,
                chrono::Local::now().format("%Y-%m")
            )
            .into_boxed_str(),
        ),
    )
    .await;
    assert_eq!(charge.status, StatusCode::CREATED);
    let charge: serde_json::Value = serde_json::from_str(&charge.body).unwrap();
    assert_eq!(charge["data"]["installments"], 10);
    let charge_id = charge["data"]["id"].as_i64().unwrap();

    let bad = send_json("PATCH", format!("/cards/{id}"), r#"{"last4":"12"}"#).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad = send_json(
        "PATCH",
        format!("/cards/{id}/charges/{charge_id}"),
        r#"{"installments":"many"}"#,
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let index = get(&c.app, "/cards", Some(&cookie)).await;
    assert_eq!(index.status, StatusCode::OK);
    assert!(index.body.contains("Nubank") && index.body.contains("1234"));
    assert!(
        index
            .body
            .contains(&format!(r#"<a class="open-btn" href="/cards/{id}""#))
    );

    let page = get(&c.app, &format!("/cards/{id}"), Some(&cookie)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("TV") && page.body.contains("1/10"));
    assert!(
        page.body.contains(r#"<a href="/cards">"#),
        "breadcrumb back to the cards"
    );

    let gone = send_json("DELETE", format!("/cards/{id}/charges/{charge_id}"), "").await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let gone = send_json("DELETE", format!("/cards/{id}"), "").await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(
        get(&c.app, &format!("/cards/{id}"), Some(&cookie))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn balance_page_registers_incomes_and_money_in() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    let json = [("content-type", "application/json")];
    let send_json = |method: &'static str, path: String, body: &'static str| {
        let app = c.app.clone();
        let cookie = cookie.clone();
        async move { send(&app, method, &path, Some(&cookie), Some(body), &json).await }
    };

    let made = send_json(
        "POST",
        "/balance/incomes".into(),
        r#"{"name":"Salary","amount":"5.000,00","pay_day":"1"}"#,
    )
    .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let income: serde_json::Value = serde_json::from_str(&made.body).unwrap();
    let id = income["data"]["id"].as_i64().unwrap();
    let bad = send_json(
        "PATCH",
        format!("/balance/incomes/{id}"),
        r#"{"pay_day":"40"}"#,
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let money_in = send_json(
        "POST",
        "/balance/deposits".into(),
        r#"{"description":"freelance","amount":"750,00","person":"Ana"}"#,
    )
    .await;
    assert_eq!(money_in.status, StatusCode::CREATED);

    let month = chrono::Local::now().format("%Y-%m").to_string();
    let unmarked = get(&c.app, "/balance", Some(&cookie)).await;
    assert!(
        unmarked
            .body
            .contains(&format!(r#"action="/balance/incomes/{id}/months/{month}""#)),
        "each income has a received check for the month"
    );
    let marked = send_json(
        "PATCH",
        format!("/balance/incomes/{id}/months/{month}"),
        r#"{"paid":true}"#,
    )
    .await;
    assert_eq!(marked.status, StatusCode::OK);

    let page = get(&c.app, "/balance", Some(&cookie)).await;
    assert_eq!(page.status, StatusCode::OK);
    let deposits = &page.body[page.body.find(r#"id="deposits-title""#).unwrap()..];
    let deposits_title = &deposits[..deposits.find("</h2>").unwrap()];
    assert!(
        deposits_title.contains(&crate::i18n::t("en", &format!("month.{}", &month[5..]))),
        "money in names the month it shows: {deposits_title}"
    );
    assert_eq!(
        page.body.matches(r#"<select name="person""#).count(),
        4,
        "incomes and money in (rows and new-row templates) pick a household member"
    );
    assert!(
        page.body
            .contains(r#"<option value="Ana" selected>Ana</option>"#),
        "the deposit belongs to Ana"
    );
    assert!(page.body.contains("Salary") && page.body.contains("freelance"));
    assert!(
        page.body.contains("R$ 5,750.00"),
        "balance: salary marked received plus the deposit"
    );

    let gone = send_json("DELETE", format!("/balance/incomes/{id}"), "").await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn ledger_fixed_bills_piggy_bank_and_wishes_pages() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    let json = [("content-type", "application/json")];
    let send_json = |method: &'static str, path: String, body: String| {
        let app = c.app.clone();
        let cookie = cookie.clone();
        async move { send(&app, method, &path, Some(&cookie), Some(&body), &json).await }
    };
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let month = &today[..7];

    let bill = send_json(
        "POST",
        "/transactions".into(),
        format!(r#"{{"description":"Water","amount":"89,90","due_date":"{today}"}}"#),
    )
    .await;
    assert_eq!(bill.status, StatusCode::CREATED);
    let fixed = send_json(
        "POST",
        "/fixed".into(),
        r#"{"name":"Internet","amount":"120,00","due_day":"10","method":"pix"}"#.into(),
    )
    .await;
    assert_eq!(fixed.status, StatusCode::CREATED);
    let wish = send_json(
        "POST",
        "/wishes".into(),
        r#"{"item":"TV","link":"https://example.com/tv","price":"3.299,90"}"#.into(),
    )
    .await;
    assert_eq!(wish.status, StatusCode::CREATED);
    let bad = send_json(
        "POST",
        "/wishes".into(),
        r#"{"item":"x","price":"lots"}"#.into(),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let home = get(&c.app, "/", Some(&cookie)).await;
    assert!(
        home.body.contains(&format!(
            r#"<a class="stat" href="/transactions?status=bill&amp;month={month}">"#
        )) && home.body.contains("R$ 89.90")
    );
    assert!(
        home.body
            .contains(&format!(r#"<a class="stat" href="/fixed?month={month}">"#))
            && home.body.contains("R$ 120.00")
    );

    let fixed: serde_json::Value = serde_json::from_str(&fixed.body).unwrap();
    let id = fixed["data"]["id"].as_i64().unwrap();
    let paid = send_json(
        "PATCH",
        format!("/fixed/{id}/months/{month}"),
        r#"{"paid":true}"#.into(),
    )
    .await;
    assert!(paid.body.contains(r#""paid":true"#));

    let page = get(&c.app, "/transactions", Some(&cookie)).await;
    assert!(
        page.body.contains("Water") && page.body.contains("Internet"),
        "bills and paid fixed bills share the ledger"
    );
    assert!(
        page.body
            .contains(&format!(r#"name="month" value="{month}""#)),
        "the ledger opens on the current month"
    );
    let page = get(&c.app, "/transactions?status=bill", Some(&cookie)).await;
    assert!(
        page.body.contains("Water") && !page.body.contains("Internet"),
        "filtered by type"
    );
    assert!(
        page.body.contains(r#"name="status" value="bill""#),
        "the month picker and search keep the type filter"
    );
    let bill: serde_json::Value = serde_json::from_str(&bill.body).unwrap();
    let paid = send_json(
        "PATCH",
        format!("/transactions/{}", bill["data"]["id"]),
        r#"{"paid":true}"#.into(),
    )
    .await;
    assert!(paid.body.contains(r#""paid":true"#), "{}", paid.body);
    let retyped = send_json(
        "PATCH",
        format!("/transactions/{}", bill["data"]["id"]),
        r#"{"type":"one_off"}"#.into(),
    )
    .await;
    assert!(
        retyped.body.contains(r#""type":"one_off""#),
        "{}",
        retyped.body
    );
    let page = get(&c.app, "/transactions", Some(&cookie)).await;
    assert!(
        page.body.contains(r#"name="type""#),
        "one-off entries offer a type picker"
    );

    let pot = send_json(
        "POST",
        "/pots".into(),
        r#"{"name":"Cofrinho","target":"5.000,00"}"#.into(),
    )
    .await;
    assert_eq!(pot.status, StatusCode::CREATED, "{}", pot.body);
    let pot: serde_json::Value = serde_json::from_str(&pot.body).unwrap();
    let moved = send_json(
        "POST",
        format!("/pots/{}/move", pot["data"]["id"]),
        r#"{"amount":"300,00"}"#.into(),
    )
    .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
    let overdraw = send_json(
        "POST",
        format!("/pots/{}/move", pot["data"]["id"]),
        r#"{"amount":"500,00","out":"true"}"#.into(),
    )
    .await;
    assert_eq!(overdraw.status, StatusCode::CONFLICT, "{}", overdraw.body);
    assert!(
        overdraw
            .body
            .contains(&crate::i18n::t("en", "pots.not_enough")),
        "says why, in words"
    );
    let card = tools::call(&c.db, "cards_create", json!({"name": "Nubank"})).unwrap();
    let paid = send_json(
        "PATCH",
        format!("/cards/{}/bills/{month}", card["id"]),
        r#"{"paid":true}"#.into(),
    )
    .await;
    assert!(paid.body.contains(r#""paid":true"#), "{}", paid.body);
    let page = get(&c.app, "/pots", Some(&cookie)).await;
    assert!(page.body.contains("Cofrinho") && page.body.contains("R$ 300.00"));
    let home = get(&c.app, "/", Some(&cookie)).await;
    assert!(
        home.body.contains(r#"class="pane pot""#),
        "home shows the piggy bank"
    );
    let page = get(&c.app, "/fixed", Some(&cookie)).await;
    assert!(page.body.contains("Internet") && page.body.contains(r#"class="check checked""#));
    let page = get(&c.app, "/wishes", Some(&cookie)).await;
    assert!(page.body.contains(r#"href="https://example.com/tv""#));

    for path in ["/shopping", "/transactions", "/fixed", "/balance"] {
        let page = get(&c.app, path, Some(&cookie)).await;
        assert!(
            page.body.contains(r#"type="month""#),
            "{path} has a month filter"
        );
        assert!(
            page.body.contains("data-toggle-month"),
            "{path} folds the month filter into a calendar icon"
        );
    }
    let old = get(&c.app, "/transactions?month=2001-01", Some(&cookie)).await;
    assert!(!old.body.contains("Water"), "filtered by due month");
    let old = get(&c.app, "/fixed?month=2001-01", Some(&cookie)).await;
    assert!(old.body.contains("Internet") && !old.body.contains(r#"class="check checked""#));
    let bad = get(&c.app, "/transactions?month=nope", Some(&cookie)).await;
    assert_eq!(bad.status, StatusCode::OK, "a bad month is ignored");
}

#[tokio::test]
async fn wish_links_are_only_rendered_for_http() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    tools::call(
        &c.db,
        "wishes_create",
        json!({"item": "x", "link": "javascript:alert(1)"}),
    )
    .unwrap();
    let cookie = login(&c.app, "ana", "pw").await;
    let page = get(&c.app, "/wishes", Some(&cookie)).await;
    assert!(!page.body.contains(r#"href="javascript:"#));
}

#[tokio::test]
async fn piggy_bank_moves_have_headers_follow_renames_and_can_be_undone() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    let json = [("content-type", "application/json")];
    let send_json = |method: &'static str, path: String, body: &'static str| {
        let app = c.app.clone();
        let cookie = cookie.clone();
        async move { send(&app, method, &path, Some(&cookie), Some(body), &json).await }
    };
    let pot: serde_json::Value = serde_json::from_str(
        &send_json("POST", "/pots".into(), r#"{"name":"Trip","target":"1000"}"#)
            .await
            .body,
    )
    .unwrap();
    let id = pot["data"]["id"].as_i64().unwrap();
    send_json("POST", format!("/pots/{id}/move"), r#"{"amount":"100"}"#).await;
    send_json("PATCH", format!("/pots/{id}"), r#"{"name":"Japan"}"#).await;
    let page = get(&c.app, "/pots", Some(&cookie)).await;
    assert!(
        page.body.contains(r#"data-field="target_date""#),
        "a goal date can be set"
    );
    assert!(
        !page.body.contains(&crate::i18n::t("en", "pots.of_goal")),
        "the goal is said once, in its own line"
    );
    let moves = &page.body[page.body.find(r#"id="moves-title""#).unwrap()..];
    assert!(moves.contains("<thead>"), "the moves table has headers");
    assert!(
        moves.contains("Japan") && !moves.contains("Trip"),
        "moves show the pot's current name"
    );
    let tx = crate::tools::call(
        &c.db,
        "transactions_list",
        serde_json::json!({"type": "saving"}),
    )
    .unwrap();
    let move_id = tx["data"][0]["id"].as_i64().unwrap();
    assert!(
        moves.contains(&format!(r#"action="/transactions/{move_id}""#)),
        "a wrong move can be deleted"
    );
    assert_eq!(
        send_json("DELETE", format!("/transactions/{move_id}"), "")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let pots = crate::tools::call(&c.db, "pots_list", serde_json::json!({})).unwrap();
    assert_eq!(
        pots["data"][0]["balance"], 0.0,
        "undoing the move empties the pot again"
    );
}

#[tokio::test]
async fn wishes_have_no_month_and_bare_links_open() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    crate::tools::call(
        &c.db,
        "wishes_create",
        serde_json::json!({"item": "TV", "link": "example.com/tv"}),
    )
    .unwrap();
    let page = get(&c.app, "/wishes", Some(&cookie)).await;
    assert!(
        !page.body.contains("month-filter"),
        "wishes are not monthly"
    );
    assert!(page.body.contains(r#"href="https://example.com/tv""#));
}

#[tokio::test]
async fn shopping_list_date_can_be_edited_and_future_purchases_name_their_bill() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let cookie = login(&c.app, "ana", "pw").await;
    let list = crate::tools::call(&c.db, "shopping_lists_create", serde_json::json!({})).unwrap();
    let page = get(&c.app, &format!("/shopping/{}", list["id"]), Some(&cookie)).await;
    assert!(
        page.body.contains(r#"data-field="date""#),
        "the list date is editable"
    );

    let card = crate::tools::call(
        &c.db,
        "cards_create",
        serde_json::json!({"name": "Visa", "closing_day": 2}),
    )
    .unwrap();
    crate::tools::call(
        &c.db,
        "card_charges_create",
        serde_json::json!({"card_id": card["id"], "description": "Sofa", "amount": 100.0, "date": "2099-03-01"}),
    )
    .unwrap();
    let page = get(
        &c.app,
        &format!("/cards/{}?month=2099-03", card["id"]),
        Some(&cookie),
    )
    .await;
    let row = &page.body[page.body.find("Sofa").unwrap()..];
    let row = &row[..row.find("</tr>").unwrap()];
    assert!(
        row.contains(&crate::i18n::t("en", "cards.first_bill")) && row.contains("2099"),
        "says which bill it starts on: {row}"
    );
    assert!(!row.contains(&crate::i18n::t("en", "cards.next_bill")));
}

#[test]
fn a_bad_row_is_skipped_and_logged_not_the_whole_table() {
    let (_guard, logs) = crate::logging::capture::start();
    let rows: Vec<crate::web::views::Deposit> = super::pages::rows(&serde_json::json!({"data": [
        {"id": 1, "date": "2026-12-01", "description": "ok", "person": null, "amount": 1.0},
        {"id": 2, "date": null, "description": "broken", "person": null, "amount": 1.0}
    ]}));
    assert_eq!(rows.len(), 1);
    assert!(
        logs.lines()
            .iter()
            .any(|l| l["level"] == "WARN" && l["message"] == "row skipped")
    );
}

#[tokio::test]
async fn admin_form_keeps_what_was_typed_and_login_links_home() {
    let c = ctx();
    seed_user(&c.db, "ana", "pw", "en");
    let login_page = get(&c.app, "/admin", None).await;
    let nav = &login_page.body[login_page.body.find(r#"<nav class="links""#).unwrap()..];
    assert!(
        nav[..nav.find("</nav>").unwrap()].contains(r#"href="/""#),
        "a way back home"
    );
    let admin = post(&c.app, "/admin/login", None, "password=admin-secret")
        .await
        .session()
        .unwrap();
    let dup = post(
        &c.app,
        "/admin/users",
        Some(&admin),
        "username=ana&display_name=Ana+Two&whatsapp=5511900001111&locale=en&pronouns=she&password=x1234567&confirm=x1234567",
    )
    .await;
    assert_eq!(dup.status, StatusCode::BAD_REQUEST);
    for kept in [
        r#"value="ana""#,
        r#"value="Ana Two""#,
        r#"value="5511900001111""#,
        r#"<option value="she" selected>"#,
        r#"<option value="en" selected>"#,
    ] {
        assert!(dup.body.contains(kept), "keeps {kept}");
    }
}

#[tokio::test]
async fn password_errors_say_which_field_is_wrong() {
    let c = ctx();
    seed_user(&c.db, "ana", "old-pw", "en");
    let cookie = login(&c.app, "ana", "old-pw").await;
    for (form, key) in [
        (
            "current=nope&new=new-pw-1&confirm=new-pw-1",
            "profile.password_wrong",
        ),
        (
            "current=old-pw&new=abc&confirm=abc",
            "profile.password_short",
        ),
    ] {
        let res = post(&c.app, "/profile/password", Some(&cookie), form).await;
        assert!(
            res.body.contains(&crate::i18n::t("en", key)),
            "{form}: {key}"
        );
    }
}
