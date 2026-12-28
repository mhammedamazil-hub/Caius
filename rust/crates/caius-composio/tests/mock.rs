//! The whole flow against a mock of Composio's v3.1 API. Shapes follow its OpenAPI document.
//! No key and no network are needed, so this runs in GitHub Actions.
use caius_composio::{Api, Effect, Error, Native, Tool};
use caius_protocol::AppPermission;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "ak_test";

async fn server() -> (MockServer, Api<Native>) {
    let s = MockServer::start().await;
    let api = Api(Native::at(&s.uri(), KEY.into()).unwrap());
    (s, api)
}

async fn on(s: &MockServer, verb: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(format!("/api/v3.1{p}")))
        .and(header("x-api-key", KEY))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(s)
        .await;
}

fn toolkit(slug: &str, managed: bool, mode: &str) -> Value {
    json!({
        "slug": slug, "name": slug.to_uppercase(), "no_auth": false,
        "composio_managed_auth_schemes": if managed { vec![mode] } else { vec![] },
        "auth_config_details": [{"mode": mode, "name": mode}],
        "meta": {"description": "d", "logo": format!("https://logos.composio.dev/api/{slug}"), "tools_count": 2,
                 "categories": [{"id": "email", "name": "Email"}]},
    })
}

fn acc(id: &str, status: &str) -> Value {
    json!({"id": id, "toolkit": {"slug": "gmail"}, "status": status, "status_reason": null, "is_disabled": false,
           "state": {"val": {"access_token": "SECRET"}}})
}

#[tokio::test]
async fn a_wrong_key_is_reported_as_such() {
    let s = MockServer::start().await;
    on(&s, "GET", "/toolkits", 200, json!({"items": []})).await;
    let e = |status| ResponseTemplate::new(status).set_body_json(json!({"error": {"message": "Invalid API key"}}));
    Mock::given(header("x-api-key", "wrong")).respond_with(e(401)).mount(&s).await;
    assert!(Api(Native::at(&s.uri(), KEY.into()).unwrap()).check().await.is_ok());
    assert!(matches!(Api(Native::at(&s.uri(), "wrong".into()).unwrap()).check().await, Err(Error::BadKey)));
    assert!(matches!(Native::at(&s.uri(), " ".into()), Err(Error::NoKey)));
    assert!(Native::at("http://example.com", KEY.into()).is_err(), "no key over plain http");
}

#[tokio::test]
async fn apps_come_from_the_service_page_by_page() {
    let (s, api) = server().await;
    Mock::given(path("/api/v3.1/toolkits"))
        .and(query_param("category", "email"))
        .and(query_param("search", "ma il"))
        .and(query_param("sort_by", "usage"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"items": [toolkit("gmail", true, "OAUTH2")], "next_cursor": "c2", "total_items": 7}),
            ),
        )
        .expect(1)
        .mount(&s)
        .await;
    let v = api.apps("ma il", "email", "").await.unwrap();
    assert_eq!((&v["items"][0]["name"], &v["next"], &v["total"]), (&json!("GMAIL"), &json!("c2"), &json!(7)));
    assert_eq!(v["items"][0]["logo"], "https://logos.composio.dev/api/gmail");
}

#[tokio::test]
async fn an_app_page_has_tools_defaults_relations_and_no_credentials() {
    let (s, api) = server().await;
    on(&s, "GET", "/toolkits/gmail", 200, toolkit("gmail", true, "OAUTH2")).await;
    let near = json!({"items": [toolkit("gmail", true, "OAUTH2"), toolkit("outlook", true, "OAUTH2")]});
    on(&s, "GET", "/toolkits", 200, near).await;
    on(&s, "GET", "/connected_accounts", 200, json!({"items": [acc("ca_1", "ACTIVE")]})).await;
    let t = |slug: &str, tag: &str| json!({"slug": slug, "name": slug, "description": "x", "tags": [tag], "version": "1", "input_parameters": {"type": "object"}});
    let tools = json!({"items": [t("GMAIL_FETCH", "readOnlyHint"), t("GMAIL_SEND", "createHint"), t("GMAIL_DELETE", "destructiveHint"), t("GMAIL_ODD", "important")]});
    on(&s, "GET", "/tools", 200, tools).await;
    let v = api.app("gmail").await.unwrap();
    let got: Vec<&str> = v["tools"].as_array().unwrap().iter().filter_map(|t| t["permission"].as_str()).collect();
    assert_eq!(got, ["allow", "ask", "ask", "ask"]);
    assert_eq!(v["related"].as_array().unwrap().len(), 1);
    assert_eq!(v["accounts"][0]["status"], "ACTIVE");
    assert!(!v.to_string().contains("SECRET"), "credentials never leave this crate");
}

#[tokio::test]
async fn connecting_makes_a_managed_config_then_a_link() {
    let (s, api) = server().await;
    on(&s, "GET", "/auth_configs", 200, json!({"items": []})).await;
    on(&s, "GET", "/toolkits/gmail", 200, toolkit("gmail", true, "OAUTH2")).await;
    Mock::given(method("POST"))
        .and(path("/api/v3.1/auth_configs"))
        .and(body_partial_json(
            json!({"toolkit": {"slug": "gmail"}, "auth_config": {"type": "use_composio_managed_auth"}}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"auth_config": {"id": "ac_1"}})))
        .expect(1)
        .mount(&s)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v3.1/connected_accounts/link"))
        .and(body_partial_json(json!({"auth_config_id": "ac_1", "user_id": "caius-owner", "callback_url": "caius://composio/callback"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({"link_token": "l", "redirect_url": "https://connect.composio.dev/link/l", "expires_at": "x", "connected_account_id": "ca_9"}),
        ))
        .expect(1)
        .mount(&s)
        .await;
    let v = api.connect("gmail", "caius://composio/callback").await.unwrap();
    assert_eq!((&v["url"], &v["account"]), (&json!("https://connect.composio.dev/link/l"), &json!("ca_9")));
}

#[tokio::test]
async fn an_app_without_a_shared_oauth_app_says_what_to_do() {
    let (s, api) = server().await;
    on(&s, "GET", "/auth_configs", 200, json!({"items": []})).await;
    on(&s, "GET", "/toolkits/odd", 200, toolkit("odd", false, "OAUTH2")).await;
    let e = api.connect("odd", "").await.unwrap_err().to_string();
    assert!(e.contains("your own OAuth app"), "{e}");
}

#[tokio::test]
async fn every_way_a_sign_in_can_end_is_shown_as_reported() {
    let (s, api) = server().await;
    for st in ["ACTIVE", "INITIATED", "FAILED", "EXPIRED"] {
        let mut a = acc(st, st);
        a["status_reason"] = json!("user denied access");
        on(&s, "GET", &format!("/connected_accounts/{st}"), 200, a).await;
        let got = api.account(st).await.unwrap();
        assert_eq!((got.status.as_str(), got.reason.as_str()), (st, "user denied access"));
    }
    on(&s, "DELETE", "/connected_accounts/ca_1", 200, json!({"success": true})).await;
    api.disconnect("ca_1").await.unwrap();
    assert!(matches!(api.disconnect("../x").await, Err(Error::BadId(_))));
}

#[tokio::test]
async fn running_a_tool_returns_data_or_the_apps_error() {
    let (s, api) = server().await;
    on(&s, "POST", "/tools/execute/GMAIL_FETCH", 200, json!({"successful": true, "data": {"n": 1}, "error": null}))
        .await;
    on(&s, "POST", "/tools/execute/GMAIL_SEND", 200, json!({"successful": false, "data": {}, "error": "no recipient"}))
        .await;
    let t = |slug: &str| Tool {
        slug: slug.into(),
        name: String::new(),
        description: String::new(),
        effect: Effect::Read,
        permission: AppPermission::Allow,
        version: "1".into(),
        schema: Value::Null,
    };
    let (ok, bad) = (
        api.execute(&t("GMAIL_FETCH"), Some("ca_1"), &json!({})).await.unwrap(),
        api.execute(&t("GMAIL_SEND"), None, &json!({})).await.unwrap(),
    );
    assert!(ok.0.contains("\"n\": 1") && !ok.1);
    assert_eq!(bad, ("no recipient".to_string(), true));
}
