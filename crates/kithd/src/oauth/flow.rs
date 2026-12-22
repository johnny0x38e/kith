//! Public-client authorization code flow. The callback only accepts the pending attempt.
use super::{AUTH, Account, Credentials, RESOURCE, Registration, TokenReply, api_models, token_request};
use anyhow::{Context, Result, bail, ensure};
use axum::{Router, extract::Query, routing::get};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{net::TcpListener, sync::mpsc};
use tokio_util::sync::CancellationToken;

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("secure randomness unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) struct Endpoints<'a> {
    pub token: &'a str,
    pub jwks: &'a str,
    pub models: &'a str,
}

pub(super) const OPENAI: Endpoints<'static> = Endpoints {
    token: "https://auth.openai.com/api/accounts/oauth/token",
    jwks: "https://auth.openai.com/.well-known/jwks.json",
    models: "https://api.openai.com/v1/models",
};

pub(super) struct Attempt {
    listener: TcpListener,
    state: String,
    nonce: String,
    verifier: String,
    redirect: String,
    issued: Option<String>,
}

#[derive(Deserialize)]
struct Callback {
    state: String,
    code: Option<String>,
    client_id: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Identity {
    sub: String,
    nonce: String,
    email: Option<String>,
}

fn verify(jwt: &str, keys: &JwkSet, client_id: &str, nonce: &str) -> Result<Identity> {
    let header = decode_header(jwt)?;
    let key = keys.find(&header.kid.context("missing signing key ID")?).context("unknown signing key")?;
    let mut checks = Validation::new(Algorithm::RS256);
    checks.set_required_spec_claims(&["sub", "iss", "aud", "exp"]);
    checks.set_audience(&[client_id]);
    checks.set_issuer(&[AUTH]);
    checks.leeway = 0;
    checks.validate_nbf = true;
    let claims = decode::<Identity>(jwt, &DecodingKey::from_jwk(key)?, &checks)?.claims;
    ensure!(claims.nonce == nonce && !claims.sub.is_empty(), "invalid sign-in identity");
    Ok(claims)
}

impl Attempt {
    pub(super) fn port(&self) -> Result<u16> {
        Ok(self.listener.local_addr()?.port())
    }
    pub(super) async fn begin(reg: &Registration) -> Result<(Self, String)> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let redirect = format!("http://127.0.0.1:{}/auth/callback", listener.local_addr()?.port());
        let attempt = Self {
            listener,
            state: random()?,
            nonce: random()?,
            verifier: random()?,
            redirect,
            issued: reg.client_id.clone(),
        };
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(attempt.verifier.as_bytes()));
        let mut url = reqwest::Url::parse(&format!("{AUTH}/api/accounts/authorize"))?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", attempt.issued.as_deref().unwrap_or("dynamic_agent_client")),
            ("ext_agent_host_id", &reg.host),
            ("response_type", "code"),
            ("redirect_uri", &attempt.redirect),
            ("scope", "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"),
            ("resource", RESOURCE),
            ("state", &attempt.state),
            ("nonce", &attempt.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if attempt.issued.is_none() {
            url.query_pairs_mut().append_pair("agent_name_hint", "Kith");
        }
        Ok((attempt, url.into()))
    }

    fn accept(state: &str, issued: &Option<String>, cb: Callback) -> Result<(String, String)> {
        ensure!(cb.state == state, "invalid sign-in state");
        if cb.error.is_some() {
            bail!("ChatGPT sign-in declined");
        }
        let id = cb.client_id.or_else(|| issued.clone()).context("missing client ID")?;
        ensure!(
            !id.is_empty() && id != "dynamic_agent_client" && issued.as_ref().is_none_or(|i| *i == id),
            "invalid client registration"
        );
        Ok((id, cb.code.filter(|s| !s.is_empty()).context("missing authorization code")?))
    }

    pub(super) async fn complete(
        self,
        reg: &Registration,
        endpoints: &Endpoints<'_>,
        http: &reqwest::Client,
        cancel: CancellationToken,
    ) -> Result<Account> {
        let state = self.state.clone();
        let (tx, mut rx) = mpsc::channel(1);
        let app = Router::new().route(
            "/auth/callback",
            get(move |Query(cb): Query<Callback>| async move {
                if cb.state != state || tx.try_send(cb).is_err() {
                    return (axum::http::StatusCode::BAD_REQUEST, "Invalid or expired sign-in.");
                }
                (axum::http::StatusCode::OK, "Return to Kith to check your sign-in.")
            }),
        );
        let server = axum::serve(self.listener, app);
        let callback = tokio::time::timeout(Duration::from_secs(300), async {
            tokio::select! {
                _ = cancel.cancelled() => Err(anyhow::anyhow!("sign-in cancelled")),
                _ = async { server.await } => Err(anyhow::anyhow!("callback listener stopped")),
                value = rx.recv() => value.context("callback listener stopped"),
            }
        })
        .await
        .context("ChatGPT sign-in timed out")??;
        let (id, code) = Self::accept(&self.state, &self.issued, callback)?;
        let reply: TokenReply = token_request(
            http,
            endpoints.token,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &id),
                ("code", &code),
                ("code_verifier", &self.verifier),
                ("redirect_uri", &self.redirect),
                ("resource", RESOURCE),
            ],
        )
        .await?;
        let response = http.get(endpoints.jwks).send().await.map_err(|e| super::request_error("identity", &e))?;
        let status = response.status();
        ensure!(status.is_success(), "ChatGPT identity endpoint returned {status}");
        let keys = response.json::<JwkSet>().await.map_err(|_| anyhow::anyhow!("invalid ChatGPT identity response"))?;
        let claims = verify(reply.id_token.as_deref().context("missing ID token")?, &keys, &id, &self.nonce)
            .map_err(|_| anyhow::anyhow!("ChatGPT identity verification failed"))?;
        ensure!(reg.subject.as_ref().is_none_or(|s| s == &claims.sub), "ChatGPT account changed");
        let tokens = Credentials::from_reply(reply, None)?;
        let models = api_models(http, &tokens.access_token, endpoints.models).await?;
        Ok(Account {
            use_plan: true,
            registration: Registration { host: reg.host.clone(), client_id: Some(id), subject: Some(claims.sub) },
            email: claims.email,
            tokens: Some(tokens),
            models,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::client;
    use super::*;

    #[tokio::test]
    async fn local_callback_exchange_checks_signature_nonce_and_models() {
        use axum::{Json, routing::post};
        use serde_json::json;
        let fixture: serde_json::Value = serde_json::from_str(include_str!("identity.fixture.json")).unwrap();
        let keys: JwkSet = serde_json::from_value(fixture["keys"].clone()).unwrap();
        let jwt = fixture["jwt"].as_str().unwrap();
        assert!(verify(jwt, &keys, "local-test-client", "wrong").is_err());
        assert!(verify(jwt, &keys, "other", "local-test-nonce").is_err());
        assert!(verify(&format!("{jwt}a"), &keys, "local-test-client", "local-test-nonce").is_err());
        let reg = Registration::new();
        let (mut attempt, _) = Attempt::begin(&reg).await.unwrap();
        attempt.nonce = "local-test-nonce".into();
        let callback = attempt.redirect.clone();
        let state = attempt.state.clone();
        let verifier = attempt.verifier.clone();
        let id_token = jwt.to_owned();
        let app = Router::new()
            .route("/keys", get(move || async move { Json(fixture["keys"].clone()) }))
            .route(
                "/token",
                post(move |body: String| async move {
                    assert!(body.contains(&format!("code_verifier={verifier}")));
                    assert!(body.contains("client_id=local-test-client"));
                    Json(json!({"id_token":id_token,"access_token":"test-access","refresh_token":"test-refresh",
                    "scope":"openid chatgpt.tokens.use.direct","token_type":"Bearer","expires_in":3600}))
                }),
            )
            .route(
                "/models",
                get(|headers: axum::http::HeaderMap| async move {
                    assert_eq!(headers["authorization"], "Bearer test-access");
                    Json(
                        json!({"models":[{"slug":"hidden","visibility":"hide"},{"slug":"listed","visibility":"list"}]}),
                    )
                }),
            );
        let server = super::super::tests::server(app).await;
        let task = tokio::spawn(async move {
            attempt
                .complete(
                    &reg,
                    &Endpoints {
                        token: &format!("{server}/token"),
                        jwks: &format!("{server}/keys"),
                        models: &format!("{server}/models"),
                    },
                    &client().unwrap(),
                    CancellationToken::new(),
                )
                .await
        });
        let http = client().unwrap();
        assert_eq!(http.get(format!("{callback}?state=wrong")).send().await.unwrap().status(), 400);
        let result =
            http.get(format!("{callback}?state={state}&client_id=local-test-client&code=local")).send().await.unwrap();
        assert_eq!(result.status(), 200);
        let account = tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap().unwrap();
        assert_eq!(account.models.len(), 1);
        assert_eq!(account.models[0].slug, "listed");
        assert_eq!(account.registration.subject.as_deref(), Some("local-test-subject"));
    }

    #[tokio::test]
    async fn registration_and_returning_callback_are_bound_to_attempt() {
        let mut reg = Registration::new();
        let (first, url) = Attempt::begin(&reg).await.unwrap();
        assert!(url.contains("agent_name_hint=Kith") && url.contains("code_challenge_method=S256"));
        assert!(!url.contains(&first.verifier));
        let callback = |state: &str, id: Option<&str>| Callback {
            state: state.into(),
            code: Some("code".into()),
            client_id: id.map(str::to_owned),
            error: None,
        };
        assert!(Attempt::accept(&first.state, &first.issued, callback("wrong", Some("issued"))).is_err());
        assert!(Attempt::accept(&first.state, &first.issued, callback(&first.state, None)).is_err());
        let (id, _) = Attempt::accept(&first.state, &first.issued, callback(&first.state, Some("issued"))).unwrap();
        reg.client_id = Some(id);
        let (next, url) = Attempt::begin(&reg).await.unwrap();
        assert!(!url.contains("agent_name_hint"));
        assert_ne!(first.state, next.state);
        assert!(Attempt::accept(&next.state, &next.issued, callback(&next.state, Some("wrong"))).is_err());
        assert_eq!(Attempt::accept(&next.state, &next.issued, callback(&next.state, None)).unwrap().0, "issued");
        let mut declined = callback(&next.state, None);
        declined.error = Some("access_denied".into());
        assert!(Attempt::accept(&next.state, &next.issued, declined).is_err());
    }
}
