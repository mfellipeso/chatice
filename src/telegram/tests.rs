use super::*;
use crate::agent::tests::{agent, fake};
use crate::store::users::NewUser;

fn msg(v: Value) -> Message {
    serde_json::from_value(v).unwrap()
}

fn dm(text: &str) -> Message {
    msg(
        json!({"chat": {"id": 7, "type": "private"}, "from": {"id": 7, "is_bot": false}, "text": text}),
    )
}

async fn household() -> (Agent, i64) {
    let (url, _) = fake(|_| json!({"role": "assistant", "content": "*R$ 5,00* <ok> & done"})).await;
    let a = agent(url);
    let id = store::with(&a.db, |c| {
        let ana = crate::store::users::create(
            c,
            NewUser {
                username: "ana",
                display_name: "Ana",
                locale: "en",
            },
        )
        .unwrap();
        contacts::set(c, ana.id, contacts::TELEGRAM, "5511987654321").unwrap();
        ana.id
    })
    .unwrap();
    (a, id)
}

#[test]
fn chat_style_becomes_escaped_html() {
    assert_eq!(html("*R$ 5* <b> & x"), "<b>R$ 5</b> &lt;b&gt; &amp; x");
    assert_eq!(html("2 * 3 = 6"), "2 * 3 = 6");
}

#[tokio::test]
async fn senders_share_their_phone_then_verify_it_on_the_web() {
    let (a, ana) = household().await;
    let ask = answer(&a, &dm("hi"), None, &[], "en").await.unwrap();
    assert_eq!(ask["chat_id"], 7);
    assert_eq!(
        ask["reply_markup"]["keyboard"][0][0]["request_contact"],
        true
    );

    // Someone else's contact card links nothing.
    let other = msg(
        json!({"chat": {"id": 7, "type": "private"}, "from": {"id": 7},
        "contact": {"phone_number": "5511987654321", "user_id": 99}}),
    );
    assert_eq!(answer(&a, &other, None, &[], "en").await, None);

    let own = msg(
        json!({"chat": {"id": 7, "type": "private"}, "from": {"id": 7},
        "contact": {"phone_number": "+551187654321", "user_id": 7}}),
    );
    let shared = answer(&a, &own, None, &[], "en").await.unwrap();
    assert_eq!(shared["reply_markup"]["remove_keyboard"], true);
    assert_eq!(
        shared["text"],
        i18n::t("en", "telegram.shared"),
        "the code comes from the profile"
    );
    let still_unknown = answer(&a, &dm("coffee 5"), None, &[], "en").await.unwrap();
    assert!(
        still_unknown.get("reply_markup").is_some(),
        "unconfirmed phones do not count"
    );
    // What the profile's Verify button does.
    store::with(&a.db, |c| {
        assert_eq!(
            contacts::telegram_chat(c, ana).unwrap().as_deref(),
            Some("7")
        );
        let code = contacts::issue_code(c, ana, contacts::TELEGRAM)
            .unwrap()
            .unwrap();
        assert!(contacts::confirm(c, ana, contacts::TELEGRAM, &code).unwrap());
    })
    .unwrap();
    let again = answer(&a, &own, None, &[], "en").await.unwrap();
    assert!(again["text"].as_str().unwrap().contains("Ana"), "{again}");

    let reply = answer(&a, &dm("coffee 5"), None, &[], "en").await.unwrap();
    assert_eq!(reply["text"], "<b>R$ 5,00</b> &lt;ok&gt; &amp; done");
    assert_eq!(reply["parse_mode"], "HTML");
}

#[test]
fn the_largest_photo_is_picked() {
    let m = msg(
        json!({"chat": {"id": 7, "type": "private"}, "from": {"id": 7}, "caption": "mercado",
        "photo": [{"file_id": "small", "width": 90, "height": 160}, {"file_id": "big", "width": 720, "height": 1280}]}),
    );
    assert_eq!(photo_id(&m), Some("big"));
    assert_eq!(photo_id(&dm("hi")), None);
}

#[tokio::test]
async fn photos_are_answered_with_their_caption() {
    let (a, ana) = household().await;
    store::with(&a.db, |c| {
        contacts::share_telegram(c, "5511987654321", "7").unwrap();
        contacts::telegram_chat(c, ana).unwrap();
        let code = contacts::issue_code(c, ana, contacts::TELEGRAM)
            .unwrap()
            .unwrap();
        assert!(contacts::confirm(c, ana, contacts::TELEGRAM, &code).unwrap());
    })
    .unwrap();
    let photo = msg(
        json!({"chat": {"id": 7, "type": "private"}, "from": {"id": 7},
        "photo": [{"file_id": "big", "width": 720, "height": 1280}]}),
    );
    let reply = answer(&a, &photo, Some(b"jpeg"), &[], "en").await.unwrap();
    assert_eq!(reply["parse_mode"], "HTML");
    assert_eq!(
        answer(&a, &photo, None, &[], "en").await,
        None,
        "a photo that failed to download is dropped"
    );
}

#[tokio::test]
async fn groups_need_allowed_chats_and_bots_are_ignored() {
    let (a, _) = household().await;
    let group = |chat: i64| {
        msg(json!({"chat": {"id": chat, "type": "supergroup"}, "from": {"id": 8}, "text": "hi"}))
    };
    assert_eq!(answer(&a, &group(-100), None, &[], "en").await, None);
    let unknown = answer(&a, &group(-100), None, &["-100".into()], "en")
        .await
        .unwrap();
    assert!(
        unknown.get("reply_markup").is_none(),
        "contact buttons work in private chats only"
    );
    let card = msg(
        json!({"chat": {"id": -100, "type": "supergroup"}, "from": {"id": 8},
        "contact": {"phone_number": "5511987654321", "user_id": 8}}),
    );
    assert_eq!(
        answer(&a, &card, None, &["-100".into()], "en").await,
        None,
        "codes never go to groups"
    );
    let bot = msg(
        json!({"chat": {"id": 7, "type": "private"}, "from": {"id": 9, "is_bot": true}, "text": "hi"}),
    );
    assert_eq!(answer(&a, &bot, None, &[], "en").await, None);
}
