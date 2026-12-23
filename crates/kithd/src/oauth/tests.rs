use super::*;
use axum::{Json, Router, http::StatusCode, routing::post};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::tempdir;

fn reply() -> TokenReply {
    TokenReply {
        access_token: "access-example".into(),
        refresh_token: "refresh-example".into(),
        id_token: Some("identity-example".into()),
        scope: Some(format!("openid {DIRECT}")),
        expires_in: 3600,
        token_type: "Bearer".into(),
    }
}

pub(super) fn account() -> Account {
    let mut registration = Registration::new();
    registration.client_id = Some("registered".into());
    registration.subject = Some("subject".into());
    let mut tokens = Credentials::from_reply(reply(), None).unwrap();
    tokens.expires_at = 0;
    let models = serde_json::from_value(json!([{"slug":"example/model","display_name":"Example","visibility":"list",
        "supported_reasoning_levels":[{"effort":"high"}]}]))
    .unwrap();
    Account { registration, email: Some("user@example.org".into()), tokens: Some(tokens), models, use_plan: true }
}

#[test]
fn grant_validation_and_public_settings() {
    let mut declined = reply();
    declined.scope = Some("openid email".into());
    assert!(Credentials::from_reply(declined, None).is_err());
    let dir = tempdir().unwrap();
    save(dir.path(), &account()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(dir.path().join(FILE).metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    let saved = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!saved.contains("example/model"));
    let cache = kith_paths::data(dir.path()).join(kith_paths::OPENAI_MODELS);
    let list = std::fs::read_to_string(cache).unwrap();
    assert!(list.contains("example/model"));
    assert!(!list.contains("access-example"));
    let settings = crate::provider_config::provider_settings(dir.path()).unwrap();
    let serialized = serde_json::to_string(&settings).unwrap();
    for private in ["access-example", "refresh-example", "identity-example", "registered", "subject"] {
        assert!(!serialized.contains(private));
    }
    let oa = settings.providers.iter().find(|p| p.id == "openai").unwrap();
    assert_eq!(oa.models.len(), 1);
    assert_eq!(oa.models[0].protocol.as_deref(), Some("responses"));
    assert_eq!(oa.plan_account.as_deref(), Some("user@example.org"));
    assert_eq!(oa.current_model, "example/model");
}

pub(super) async fn server(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    url
}

#[tokio::test]
async fn signout_without_http_clears_local_credentials_without_confirming_revocation() {
    let dir = tempdir().unwrap();
    save(dir.path(), &account()).unwrap();
    assert!(!sign_out_inner(dir.path(), None, "https://unused.invalid/revoke").await.unwrap());
    let after = load(dir.path()).unwrap().unwrap();
    assert!(after.tokens.is_none());
    assert!(after.email.is_none());
    assert!(after.models.is_empty());
}

#[tokio::test]
async fn refresh_rotates_once_across_callers_and_signout_revokes_latest() {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let first = account();
    let host = first.registration.host.clone();
    save(home, &first).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let url=server(Router::new().route("/token",post(move |body:String|async move{
        count.fetch_add(1,Ordering::SeqCst);
        assert!(body.contains("refresh_token=refresh-example") && body.contains("client_id=registered"));
        assert!(!body.contains("scope="));
        Json(json!({"access_token":"new-access","refresh_token":"rotated","expires_in":3600,"token_type":"Bearer"}))
    })).route("/revoke",post(|body:String|async move{
        assert!(body.contains("token=rotated") && body.contains("token_type_hint=refresh_token"));
        StatusCode::OK
    }))).await;
    let http = client().unwrap();
    let endpoint = format!("{url}/token");
    let (a, b) = tokio::join!(access(home, &http, &endpoint), access(home, &http, &endpoint));
    assert_eq!(a.unwrap(), "new-access");
    assert_eq!(b.unwrap(), "new-access");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(sign_out(home, &http, &format!("{url}/revoke")).await.unwrap());
    let after = load(home).unwrap().unwrap();
    assert!(after.tokens.is_none());
    assert_eq!(after.registration.host, host);
    assert_eq!(after.registration.client_id.as_deref(), Some("registered"));
    assert!(access(home, &http, &endpoint).await.is_err());
    let text = std::fs::read_to_string(home.join(FILE)).unwrap();
    assert!(!text.contains("rotated") && !text.contains("identity-example"));
}

#[test]
fn stale_model_cache_cannot_change_account_models() {
    let home = tempdir().unwrap();
    save(home.path(), &account()).unwrap();
    let cache = kith_paths::data(home.path()).join(kith_paths::OPENAI_MODELS);
    std::fs::write(cache, r#"[{"slug":"other","visibility":"list"}]"#).unwrap();
    let restored = load(home.path()).unwrap().unwrap();
    assert!(restored.models.is_empty());
    assert!(restored.tokens.is_some());
}

#[tokio::test]
async fn retryable_failure_keeps_tokens_but_invalid_grant_clears_them() {
    let dir = tempdir().unwrap();
    save(dir.path(), &account()).unwrap();
    let url = server(
        Router::new()
            .route("/temporary", post(|| async { StatusCode::SERVICE_UNAVAILABLE }))
            .route("/expired", post(|| async { (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid_grant"}))) })),
    )
    .await;
    let http = client().unwrap();
    for (path, retained) in [("temporary", true), ("expired", false)] {
        assert!(access(dir.path(), &http, &format!("{url}/{path}")).await.is_err());
        assert_eq!(load(dir.path()).unwrap().unwrap().tokens.is_some(), retained);
    }
}

#[tokio::test]
async fn failed_revocation_still_signs_out_locally() {
    let dir = tempdir().unwrap();
    save(dir.path(), &account()).unwrap();
    let url = server(Router::new().route("/", post(|| async { StatusCode::BAD_REQUEST }))).await;
    assert!(!sign_out(dir.path(), &client().unwrap(), &url).await.unwrap());
    assert!(load(dir.path()).unwrap().unwrap().tokens.is_none());
}

#[tokio::test]
async fn stream_refreshes_on_401_maps_context_overflow_and_blocks_silent_key_fallback() {
    use axum::{http::HeaderMap, routing::get};
    use futures::StreamExt as _;
    use kith_core::provider::{ProviderEvent, ProviderStop, ThinkingMode};
    use kith_protocol::message::Message;

    let dir = tempdir().unwrap();
    let mut active = account();
    active.tokens.as_mut().unwrap().expires_at = now() + 3600;
    save(dir.path(), &active).unwrap();

    let url = server(
        Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(json!({
                        "access_token": "refreshed-access",
                        "refresh_token": "rotated-2",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/responses",
                post(|headers: HeaderMap| async move {
                    if headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer access-example") {
                        return (StatusCode::UNAUTHORIZED, "stale".to_string());
                    }
                    assert_eq!(headers["authorization"], "Bearer refreshed-access");
                    (
                        StatusCode::OK,
                        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"ok\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{}}\n\n".to_string(),
                    )
                }),
            )
            .route(
                "/overflow",
                post(|| async {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error": {"code": "context_length_exceeded", "message": "too large"}})),
                    )
                }),
            )
            .route(
                "/models",
                get(|headers: HeaderMap| async move {
                    assert_eq!(headers["authorization"], "Bearer refreshed-access");
                    Json(json!({"models": [{"slug": "gpt-5.2", "display_name": "GPT-5.2", "visibility": "list"}]}))
                }),
            ),
    )
    .await;

    let provider = ChatGpt {
        home: dir.path().into(),
        models: active.models.iter().map(PlanModel::info).collect(),
        http: client().unwrap(),
    };
    let req = ChatRequest {
        model: "example/model".into(),
        system: String::new(),
        messages: vec![Message::user_text("hi")],
        tools: Vec::new(),
        max_tokens: 16,
        temperature: None,
        thinking: ThinkingMode::ProviderDefault,
        end_user: None,
        session_id: None,
    };
    let events: Vec<_> = provider
        .send_responses(&req, &format!("{url}/token"), &format!("{url}/responses"))
        .await
        .unwrap()
        .collect()
        .await;
    assert!(matches!(&events[0], Ok(ProviderEvent::TextDelta(t)) if t == "ok"));
    assert!(matches!(&events[1], Ok(ProviderEvent::Done(ProviderStop::EndTurn))));

    let overflow = provider.send_responses(&req, &format!("{url}/token"), &format!("{url}/overflow")).await;
    assert!(matches!(overflow, Err(ProviderError::ContextOverflow)));

    // Refresh updates stored plan models.
    assert!(
        refresh_models_from(dir.path(), &client().unwrap(), &format!("{url}/token"), &format!("{url}/models"))
            .await
            .unwrap()
    );
    assert_eq!(load(dir.path()).unwrap().unwrap().models[0].slug, "gpt-5.2");

    // While signed in, switching to an API key is rejected.
    assert!(check_selection(dir.path(), "gpt-5.2", true).is_err());

    // After sign-out, use_plan stays true so kithd never silently falls back to OPENAI_API_KEY.
    let mut signed_out = load(dir.path()).unwrap().unwrap();
    signed_out.tokens = None;
    signed_out.models.clear();
    save(dir.path(), &signed_out).unwrap();
    let mut cfg = kith_core::provider::ProvidersConfig::default();
    let configured = configure(dir.path(), &mut cfg).unwrap().unwrap();
    let err = configured.stream(req).await;
    assert!(matches!(err, Err(ProviderError::Auth(msg)) if msg.contains("signed out or expired")));

    // Explicitly saving with an API key switches off plan mode.
    check_selection(dir.path(), "gpt-4o", true).unwrap();
    assert!(!load(dir.path()).unwrap().unwrap().use_plan);
    assert!(configure(dir.path(), &mut cfg).unwrap().is_none());
}
