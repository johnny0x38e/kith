use anyhow::{Result, anyhow, ensure};
use reqwest::{Client, ClientBuilder};
use std::{path::Path, time::Duration};

fn build(builder: ClientBuilder, value: Option<&str>) -> Result<Client> {
    let mut builder = builder.redirect(reqwest::redirect::Policy::none());
    if let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) {
        let url = reqwest::Url::parse(value).map_err(|_| anyhow!("invalid ChatGPT proxy URL"))?;
        ensure!(
            matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h") && url.host_str().is_some(),
            "invalid ChatGPT proxy URL"
        );
        let proxy = reqwest::Proxy::all(value)
            .map_err(|_| anyhow!("invalid ChatGPT proxy URL"))?
            .no_proxy(reqwest::NoProxy::from_string("localhost,127.0.0.0/8,::1"));
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|_| anyhow!("could not build ChatGPT HTTP client"))
}

pub(super) fn client(home: &Path, streaming: bool) -> Result<Client> {
    // Config parse errors may include source text, including proxy credentials.
    let config = crate::load_config(home).map_err(|_| anyhow!("could not load ChatGPT proxy settings"))?;
    let builder = Client::builder();
    let builder = if streaming {
        builder.connect_timeout(Duration::from_secs(15))
    } else {
        builder.timeout(Duration::from_secs(25))
    };
    build(builder, config.proxy_url.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::{api_models, token_request};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tempfile::tempdir;

    #[test]
    fn validates_proxy_without_disclosing_credentials() {
        for scheme in ["http", "https", "socks5", "socks5h"] {
            let value = format!("{scheme}://user:secret@127.0.0.1:1234");
            assert!(build(Client::builder(), Some(&value)).is_ok());
        }
        for value in ["ftp://user:secret@host", "http://user:secret@", "not-a-url-secret"] {
            let error = build(Client::builder(), Some(value)).unwrap_err().to_string();
            assert!(!error.contains("secret"));
            assert!(!error.contains("user"));
        }
        assert!(build(Client::builder(), None).is_ok());
        assert!(build(Client::builder(), Some("   ")).is_ok());
    }

    #[tokio::test]
    async fn configured_proxy_routes_requests_bypasses_loopback_and_reloads() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let proxy = crate::oauth::tests::server(Router::new().fallback(move |request: axum::extract::Request| {
            let seen = seen.clone();
            async move {
                seen.fetch_add(1, Ordering::SeqCst);
                match request.uri().path() {
                    "/token" => Json(json!({"access_token":"access", "refresh_token":"refresh", "id_token":"id", "scope":"chatgpt.tokens.use.direct", "expires_in":3600, "token_type":"Bearer"})),
                    _ => Json(json!({"models":[{"slug":"model", "visibility":"list"}]})),
                }
            }
        })).await;
        let local = crate::oauth::tests::server(Router::new().fallback(|| async { "local" })).await;
        let home = tempdir().unwrap();
        let config = kith_protocol::config::Config { proxy_url: Some(proxy), ..Default::default() };
        crate::write_config(home.path(), &config).unwrap();
        let http = client(home.path(), false).unwrap();
        token_request(&http, "http://proxy-test.invalid/token", &[]).await.unwrap();
        assert_eq!(api_models(&http, "access", "http://proxy-test.invalid/models").await.unwrap().len(), 1);
        let account = crate::oauth::tests::account();
        crate::oauth::save(home.path(), &account).unwrap();
        let provider = crate::oauth::ChatGpt {
            home: home.path().into(),
            models: account.models.iter().map(crate::oauth::PlanModel::info).collect(),
            http: http.clone(),
        };
        let request = kith_core::provider::ChatRequest {
            model: "example/model".into(),
            system: String::new(),
            messages: Vec::new(),
            tools: Vec::new(),
            max_tokens: 16,
            temperature: None,
            thinking: kith_core::provider::ThinkingMode::ProviderDefault,
            end_user: None,
            session_id: None,
        };
        let _stream = provider
            .send_responses(&request, "http://proxy-test.invalid/token", "http://proxy-test.invalid/responses")
            .await
            .unwrap();
        assert!(crate::oauth::sign_out(home.path(), &http, "http://proxy-test.invalid/revoke").await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 5);
        assert_eq!(http.get(&local).send().await.unwrap().text().await.unwrap(), "local");
        assert_eq!(calls.load(Ordering::SeqCst), 5);

        std::fs::write(home.path().join("config.toml"), "proxy_url = 'http://user:secret@127.0.0.1:1'\n").unwrap();
        let error = client(home.path(), false).unwrap_err().to_string();
        assert!(!error.contains("secret") && !error.contains("user"));
        assert_eq!(calls.load(Ordering::SeqCst), 5);
    }
}
