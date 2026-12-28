//! Native HTTP + SSE client implementation backed by `reqwest`.

use crate::sse::{SseDecoder, decode_envelope};
use crate::{
    AuthMethods, ClientError, CompactResult, CreateSessionOpts, CreatedSession, DaemonVersion, Endpoint,
    InterruptResult, PluginSummary, RecentLogs, SendResult, SessionSnapshot, SessionSummary, SetModeResult,
    SkillToggleState, Transport,
};
use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use kith_protocol::auth::{DeviceTokenSummary, IssueDeviceTokenRequest, IssuedDeviceToken};
use kith_protocol::checkpoint::{CheckpointSummary, RestoreCheckpointRequest, RestoreCheckpointResult};
use kith_protocol::command::{BusyMode, ClientCommand, QueueAction, QueuedMessage};
use kith_protocol::context::SessionContext;
use kith_protocol::event::EventEnvelope;
use kith_protocol::extensions::SessionExtensions;
use kith_protocol::ids::{CheckpointId, EntryId, PermissionRequestId, ProjectId, QuestionId, RuleId, SessionId};
use kith_protocol::message::ImageAttachment;
use kith_protocol::model::Project;
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRule};
use kith_protocol::provider::{ProviderSettings, ProviderTestResult, SaveProviderRequest};
use kith_protocol::usage::UsageReport;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;

fn is_loopback_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else { return false };
    let Some(host) = url.host_str() else { return false };
    host == "localhost" || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// HTTP/JSON + SSE client for communicating with a local or remote `kithd` instance.
#[derive(Clone)]
pub struct HttpSseTransport {
    endpoint: Endpoint,
    client: reqwest::Client,
}

#[derive(Deserialize)]
struct ListSessionsBody {
    sessions: Vec<SessionSummary>,
}

#[derive(Deserialize)]
struct ListProjectsBody {
    projects: Vec<Project>,
}

#[derive(Deserialize)]
struct ListRulesBody {
    rules: Vec<PermissionRule>,
}

impl HttpSseTransport {
    pub async fn turn_files(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::files::TurnFileResult>, ClientError> {
        let path = format!("/v1/sessions/{session}/turn-files");
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn turn_file_content(
        &self,
        session: &SessionId,
        turn: u32,
        file_path: &str,
    ) -> Result<Option<kith_protocol::files::TurnFileContent>, ClientError> {
        let path = format!("/v1/sessions/{session}/turn-files/{turn}");
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .query(&[("path", file_path)])
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn git_status(
        &self,
        session: &SessionId,
    ) -> Result<Option<kith_protocol::files::GitStatus>, ClientError> {
        let path = format!("/v1/sessions/{session}/git-status");
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn project_git_status(
        &self,
        project: &ProjectId,
    ) -> Result<Option<kith_protocol::files::GitStatus>, ClientError> {
        let path = format!("/v1/projects/{project}/git-status");
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn git_diff(
        &self,
        session: &SessionId,
        file_path: &str,
        staged: bool,
    ) -> Result<Option<kith_protocol::files::GitDiff>, ClientError> {
        let path = format!("/v1/sessions/{session}/git-diff");
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .query(&[("path", file_path), ("staged", if staged { "true" } else { "false" })])
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub fn desktop(endpoint: Endpoint) -> Result<Self, ClientError> {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(8))
            .read_timeout(std::time::Duration::from_secs(45));
        if is_loopback_url(&endpoint.base_url) {
            builder = builder.no_proxy();
        }
        let client = builder.build().map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(Self::with_client(endpoint, client))
    }

    pub fn server_origin(raw: &str) -> Option<String> {
        let url = reqwest::Url::parse(raw.trim()).ok()?;
        url.host_str()?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
        {
            return None;
        }
        Some(url.origin().ascii_serialization())
    }

    /// Whether this server origin uses plaintext HTTP outside loopback, so credentials cross the network unencrypted.
    pub fn insecure_server(raw: &str) -> bool {
        let Ok(url) = reqwest::Url::parse(raw.trim()) else { return false };
        url.scheme() == "http" && !is_loopback_url(raw)
    }

    pub fn new(endpoint: Endpoint) -> Self {
        let client = if is_loopback_url(&endpoint.base_url) {
            reqwest::Client::builder().no_proxy().build().unwrap_or_else(|_| reqwest::Client::new())
        } else {
            reqwest::Client::new()
        };
        Self { endpoint, client }
    }

    pub fn with_client(endpoint: Endpoint, client: reqwest::Client) -> Self {
        Self { endpoint, client }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    fn url(&self, path: &str) -> String {
        let base = self.endpoint.base_url.trim_end_matches('/');
        format!("{base}{path}")
    }

    fn with_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.endpoint.token {
            Some(tok) if !tok.is_empty() => req.bearer_auth(tok),
            _ => req,
        }
    }

    async fn check_response(resp: reqwest::Response) -> Result<reqwest::Response, ClientError> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body = resp.text().await.unwrap_or_default();
        Err(crate::parse_api_error(status.as_u16(), &body))
    }

    pub fn is_local(&self) -> bool {
        is_loopback_url(&self.endpoint.base_url)
    }

    pub async fn healthz(&self) -> Result<(), ClientError> {
        let resp =
            self.client.get(self.url("/healthz")).send().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn version(&self) -> Result<DaemonVersion, ClientError> {
        let resp =
            self.client.get(self.url("/v1/version")).send().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn issue_login_code(
        &self,
        origin: &str,
        share: bool,
    ) -> Result<kith_protocol::auth::IssuedLoginCode, ClientError> {
        let parsed = reqwest::Url::parse(origin).map_err(|e| ClientError::Transport(e.to_string()))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.path() != "/"
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(ClientError::Transport("expected an HTTP or HTTPS server address".into()));
        }
        let origin = parsed.origin().ascii_serialization();
        let req = kith_protocol::auth::IssueLoginCodeRequest { origin: origin.clone(), share };
        let resp = self
            .with_auth(self.client.post(self.url("/v1/auth/login-code")))
            .json(&req)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let link: kith_protocol::auth::IssuedLoginCode =
            Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        if !link
            .url
            .strip_prefix(&format!("{origin}/?quick-login=1#login="))
            .is_some_and(|code| code.len() == 64 && code.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(ClientError::Transport("invalid sign-in link from service".into()));
        }
        Ok(link)
    }

    pub async fn remote_access(&self) -> Result<kith_protocol::remote::RemoteAccessStatus, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/remote")))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn update_remote_access(
        &self,
        req: &kith_protocol::remote::UpdateRemoteAccessRequest,
    ) -> Result<kith_protocol::remote::RemoteAccessStatus, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url("/v1/remote")))
            .json(req)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn list_projects(&self) -> Result<Vec<Project>, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/projects")))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let body: ListProjectsBody =
            Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.projects)
    }

    pub async fn browse(
        &self,
        req: &kith_protocol::files::Browse,
    ) -> Result<kith_protocol::files::Contents, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url("/v1/browse")))
            .json(req)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    /// Upload a file into the session workspace (`POST /v1/sessions/{id}/upload?name=…`)
    /// and return its path relative to the session working directory.
    pub async fn upload_file(
        &self,
        session: &SessionId,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<kith_protocol::files::UploadFileResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/upload"))))
            .query(&[("name", name)])
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    /// Register a project directory on the kithd machine (`POST /v1/projects`). An already
    /// registered root returns the existing project.
    pub async fn add_project(&self, path: &str) -> Result<Project, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url("/v1/projects")))
            .json(&json!({ "path": path }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn delete_project(&self, project: &ProjectId) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url(&format!("/v1/projects/{project}"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn config(&self) -> Result<kith_protocol::config::Config, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/config")))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn web_search_settings(&self) -> Result<kith_protocol::config::WebSearchSettings, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/search/config")))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn save_web_search_settings(
        &self,
        req: &kith_protocol::config::SaveWebSearchRequest,
    ) -> Result<kith_protocol::config::WebSearchSettings, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url("/v1/search/config")))
            .json(req)
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn select_model(&self, session: &SessionId, provider: &str, model: &str) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.patch(self.url(&format!("/v1/sessions/{session}"))))
            .json(&json!({ "provider": provider, "model": model }))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn rename_session(&self, session: &SessionId, title: &str) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.patch(self.url(&format!("/v1/sessions/{session}"))))
            .json(&json!({ "title": title }))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn set_session_archived(&self, session: &SessionId, archived: bool) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.patch(self.url(&format!("/v1/sessions/{session}"))))
            .json(&json!({ "archived": archived }))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn set_session_pinned(&self, session: &SessionId, pinned: bool) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.patch(self.url(&format!("/v1/sessions/{session}"))))
            .json(&json!({ "pinned": pinned }))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn regenerate_session_title(&self, session: &SessionId) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/regenerate-title"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn delete_session(&self, session: &SessionId) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url(&format!("/v1/sessions/{session}"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn list_memories(
        &self,
        scope: kith_protocol::memory::MemoryScope,
        project: Option<&ProjectId>,
    ) -> Result<Vec<kith_protocol::memory::MemoryRecord>, ClientError> {
        let mut req = self.with_auth(self.client.get(self.url("/v1/memory"))).query(&[("scope", scope_name(scope))]);
        if let Some(project) = project {
            req = req.query(&[("project_id", project.as_str())]);
        }
        let resp = req.send().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        let body: Value =
            Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        serde_json::from_value(body.get("memories").cloned().unwrap_or_else(|| json!([])))
            .map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn update_memory(&self, id: &str, content: &str) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.patch(self.url(&format!("/v1/memory/{id}"))))
            .json(&json!({"content": content}))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn delete_memory(&self, id: &str) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url(&format!("/v1/memory/{id}"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn recent_logs(&self, limit: usize) -> Result<RecentLogs, ClientError> {
        let req = self.with_auth(self.client.get(self.url("/v1/logs"))).query(&[("limit", limit.to_string())]);
        let resp = req.send().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn usage_report(
        &self,
        session_id: Option<&SessionId>,
        project_id: Option<&ProjectId>,
    ) -> Result<UsageReport, ClientError> {
        let mut req = self.with_auth(self.client.get(self.url("/v1/usage")));
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(session) = session_id {
            query.push(("session_id", session.as_str().to_string()));
        }
        if let Some(project) = project_id {
            query.push(("project_id", project.as_str().to_string()));
        }
        if !query.is_empty() {
            req = req.query(&query);
        }
        let resp = req.send().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn list_artifacts(
        &self,
        session_id: Option<&SessionId>,
        project_id: Option<&ProjectId>,
        kind: Option<kith_protocol::artifact::ArtifactKind>,
        limit: Option<usize>,
    ) -> Result<Vec<kith_protocol::artifact::Artifact>, ClientError> {
        let mut req = self.with_auth(self.client.get(self.url("/v1/artifacts")));
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(session) = session_id {
            query.push(("session_id", session.as_str().to_string()));
        }
        if let Some(project) = project_id {
            query.push(("project_id", project.as_str().to_string()));
        }
        if let Some(kind) = kind {
            query.push(("kind", kind.as_str().to_string()));
        }
        if let Some(limit) = limit {
            query.push(("limit", limit.to_string()));
        }
        if !query.is_empty() {
            req = req.query(&query);
        }
        let resp = req.send().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        let body: kith_protocol::artifact::ArtifactListResponse =
            Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        Ok(body.artifacts)
    }

    pub async fn list_session_artifacts(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::artifact::Artifact>, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/artifacts"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        let body: kith_protocol::artifact::ArtifactListResponse =
            Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        Ok(body.artifacts)
    }

    pub async fn artifact_content(
        &self,
        id: &kith_protocol::ids::ArtifactId,
        fallback_name: &str,
    ) -> Result<kith_protocol::artifact::ArtifactContent, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/artifacts/{id}/content"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let media_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_owned();
        let file_name = resp
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .and_then(crate::parse_disposition_filename)
            .unwrap_or_else(|| fallback_name.to_owned());
        let bytes = resp.bytes().await.map_err(|err| ClientError::Transport(err.to_string()))?.to_vec();
        Ok(kith_protocol::artifact::ArtifactContent { artifact_id: id.clone(), media_type, file_name, bytes })
    }

    async fn plan_action<T: serde::de::DeserializeOwned>(
        &self,
        action: &str,
        id: Option<&str>,
    ) -> Result<T, ClientError> {
        let request = self.with_auth(self.client.post(self.url(&format!("/v1/providers/openai/{action}"))));
        let response = match id {
            Some(id) => request.json(id),
            None => request,
        }
        .send()
        .await
        .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(response).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn start_chatgpt_login(&self) -> Result<kith_protocol::provider::LoginStart, ClientError> {
        let start: kith_protocol::provider::LoginStart = self.plan_action("login", None).await?;
        if !start.url.starts_with("https://auth.openai.com/api/accounts/authorize?")
            || start.url.chars().any(char::is_control)
        {
            return Err(ClientError::Transport("invalid authorization URL".into()));
        }
        Ok(start)
    }

    pub async fn finish_chatgpt_login(&self, id: &str) -> Result<bool, ClientError> {
        self.plan_action("finish", Some(id)).await
    }

    pub async fn logout_chatgpt(&self) -> Result<bool, ClientError> {
        self.plan_action("logout", None).await
    }

    pub async fn provider_settings(&self) -> Result<ProviderSettings, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/providers")))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn refresh_provider_models(&self, provider: &str) -> Result<ProviderSettings, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url("/v1/providers/models/refresh")))
            .json(&serde_json::json!({"provider": provider}))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn save_provider(&self, request: &SaveProviderRequest) -> Result<ProviderSettings, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url("/v1/providers")))
            .json(request)
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn delete_provider(&self, id: &str) -> Result<ProviderSettings, ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url(&format!("/v1/providers/{id}"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn test_provider(&self, request: &SaveProviderRequest) -> Result<ProviderTestResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url("/v1/providers/test")))
            .json(request)
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn list_rules(&self) -> Result<Vec<PermissionRule>, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/rules")))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        let body: ListRulesBody =
            Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        Ok(body.rules)
    }

    pub async fn save_rule(
        &self,
        id: Option<&RuleId>,
        input: &kith_protocol::permission::RuleInput,
    ) -> Result<PermissionRule, ClientError> {
        let request = match id {
            Some(id) => self.client.put(self.url(&format!("/v1/rules/{id}"))),
            None => self.client.post(self.url("/v1/rules")),
        };
        let resp =
            self.with_auth(request).json(input).send().await.map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn delete_rule(&self, id: &RuleId) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url(&format!("/v1/rules/{id}"))))
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn save_config(
        &self,
        request: &kith_protocol::config::SaveConfigRequest,
    ) -> Result<kith_protocol::config::Config, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url("/v1/config")))
            .json(request)
            .send()
            .await
            .map_err(|err| ClientError::Transport(err.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|err| ClientError::Transport(err.to_string()))
    }

    pub async fn auth_methods(&self) -> Result<AuthMethods, ClientError> {
        let resp = self
            .client
            .get(self.url("/v1/auth/methods"))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn set_owner_password(&self, password: &str) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url("/v1/auth/password")))
            .json(&json!({ "password": password }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn clear_owner_password(&self) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url("/v1/auth/password")))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn list_devices(&self) -> Result<Vec<DeviceTokenSummary>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            devices: Vec<DeviceTokenSummary>,
        }
        let resp = self
            .with_auth(self.client.get(self.url("/v1/auth/devices")))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let body: Body =
            Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.devices)
    }

    pub async fn create_device(
        &self,
        label: impl Into<String>,
        expires_in_days: Option<u64>,
    ) -> Result<IssuedDeviceToken, ClientError> {
        self.issue_device(IssueDeviceTokenRequest { label: label.into(), expires_in_days, expires_in_hours: None })
            .await
    }

    pub async fn issue_device(&self, req: IssueDeviceTokenRequest) -> Result<IssuedDeviceToken, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url("/v1/auth/devices")))
            .json(&req)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn revoke_device(&self, id: &str) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.delete(self.url(&format!("/v1/auth/devices/{id}"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn create_session(&self, opts: CreateSessionOpts) -> Result<CreatedSession, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url("/v1/sessions")))
            .json(&opts)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn list_sessions(
        &self,
        project_id: Option<&ProjectId>,
        limit: Option<usize>,
    ) -> Result<Vec<SessionSummary>, ClientError> {
        self.list_sessions_with_archived(project_id, false, limit).await
    }

    pub async fn list_sessions_with_archived(
        &self,
        project_id: Option<&ProjectId>,
        include_archived: bool,
        limit: Option<usize>,
    ) -> Result<Vec<SessionSummary>, ClientError> {
        let mut req = self.with_auth(self.client.get(self.url("/v1/sessions")));
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(pid) = project_id {
            query.push(("project_id", pid.as_str().to_string()));
        }
        if include_archived {
            query.push(("include_archived", "true".into()));
        }
        if let Some(n) = limit {
            query.push(("limit", n.to_string()));
        }
        if !query.is_empty() {
            req = req.query(&query);
        }
        let resp = req.send().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let body: ListSessionsBody = resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.sessions)
    }

    /// Fetch the session snapshot. The whole request, including reading the body, is bounded by
    /// [`crate::SESSION_LOAD_TIMEOUT`] so a stalled remote connection fails instead of hanging (K-260).
    pub async fn get_session(&self, session: &SessionId) -> Result<SessionSnapshot, ClientError> {
        self.session_json(&format!("/v1/sessions/{session}")).await
    }

    pub async fn get_session_tail(&self, session: &SessionId) -> Result<SessionSnapshot, ClientError> {
        self.session_json(&format!("/v1/sessions/{session}?tail=true")).await
    }

    pub async fn get_history(
        &self,
        session: &SessionId,
        cursor: &kith_protocol::history::HistoryCursor,
        from: Option<usize>,
    ) -> Result<kith_protocol::history::HistoryPage, ClientError> {
        let mut path = format!("/v1/sessions/{session}/history?leaf={}&before={}", cursor.leaf, cursor.before);
        if let Some(target) = from {
            path.push_str(&format!("&from={target}"));
        }
        self.session_json(&path).await
    }

    async fn session_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let req = self.with_auth(self.client.get(self.url(path))).timeout(crate::SESSION_LOAD_TIMEOUT);
        let resp = req
            .send()
            .await
            .map_err(|e| if e.is_timeout() { ClientError::Timeout } else { ClientError::Transport(e.to_string()) })?;
        let resp = Self::check_response(resp).await?;
        resp.json()
            .await
            .map_err(|e| if e.is_timeout() { ClientError::Timeout } else { ClientError::Transport(e.to_string()) })
    }

    pub async fn send_with_mode(
        &self,
        session: &SessionId,
        text: String,
        mode: BusyMode,
    ) -> Result<SendResult, ClientError> {
        let path = format!("/v1/sessions/{session}/messages");
        let body = json!({"text":text,"busy_mode":mode});
        let resp = self
            .with_auth(self.client.post(self.url(&path)))
            .json(&body)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn send_with_mode_and_images(
        &self,
        session: &SessionId,
        text: String,
        images: Vec<ImageAttachment>,
        mode: BusyMode,
    ) -> Result<SendResult, ClientError> {
        let path = format!("/v1/sessions/{session}/messages");
        let body = json!({"text":text,"images":images,"busy_mode":mode});
        let resp = self
            .with_auth(self.client.post(self.url(&path)))
            .json(&body)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, ClientError> {
        let path = format!("/v1/sessions/{session}/queue");
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn update_queued(
        &self,
        session: &SessionId,
        row: i64,
        action: QueueAction,
    ) -> Result<Vec<QueuedMessage>, ClientError> {
        let path = format!("/v1/sessions/{session}/queue/{row}");
        let resp = self
            .with_auth(self.client.patch(self.url(&path)))
            .json(&action)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn send_message(&self, session: &SessionId, text: impl Into<String>) -> Result<SendResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/messages"))))
            .json(&json!({ "text": text.into() }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn steer(
        &self,
        session: &SessionId,
        text: impl Into<String>,
        now: bool,
    ) -> Result<SendResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/steer"))))
            .json(&json!({ "text": text.into(), "now": now }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn interrupt(&self, session: &SessionId) -> Result<InterruptResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/interrupt"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn compact_session(&self, session: &SessionId) -> Result<CompactResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/compact"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn fork_session(
        &self,
        session: &SessionId,
        from_entry: Option<&EntryId>,
    ) -> Result<CreatedSession, ClientError> {
        self.fork_session_at(session, from_entry, false).await
    }

    pub async fn fork_session_at(
        &self,
        session: &SessionId,
        from_entry: Option<&EntryId>,
        before: bool,
    ) -> Result<CreatedSession, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/fork"))))
            .json(&json!({ "from_entry": from_entry, "before": before }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn edit_message(&self, session: &SessionId, entry_id: &EntryId, text: String) -> Result<(), ClientError> {
        self.edit_message_with_restore(session, entry_id, text, None).await
    }

    pub async fn edit_message_with_restore(
        &self,
        session: &SessionId,
        entry_id: &EntryId,
        text: String,
        restore_checkpoint: Option<&CheckpointId>,
    ) -> Result<(), ClientError> {
        let body = match restore_checkpoint {
            Some(cid) => json!({ "entry_id": entry_id, "text": text, "restore_checkpoint": cid }),
            None => json!({ "entry_id": entry_id, "text": text }),
        };
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/edit"))))
            .json(&body)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn list_checkpoints(&self, session: &SessionId) -> Result<Vec<CheckpointSummary>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Resp {
            checkpoints: Vec<CheckpointSummary>,
        }
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/checkpoints"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let body: Resp = resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.checkpoints)
    }

    pub async fn list_shell_jobs(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::event::ShellJobView>, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/jobs"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let body: kith_protocol::event::ShellJobList =
            resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.jobs)
    }

    pub async fn stop_shell_job(
        &self,
        session: &SessionId,
        job: &str,
    ) -> Result<kith_protocol::event::ShellJob, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/jobs/{job}/stop"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn list_subagents(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::event::SubagentTask>, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/subagents"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let body: kith_protocol::event::SubagentTaskList =
            resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.tasks)
    }

    pub async fn stop_subagent(
        &self,
        session: &SessionId,
        child: &SessionId,
    ) -> Result<kith_protocol::event::SubagentStopResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/subagents/{child}/stop"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn subagent_detail(
        &self,
        session: &SessionId,
        child: &SessionId,
    ) -> Result<kith_protocol::event::SubagentDetail, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/subagents/{child}"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn restore_checkpoint(
        &self,
        session: &SessionId,
        checkpoint: &CheckpointId,
        dry_run: bool,
    ) -> Result<RestoreCheckpointResult, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/checkpoints/{checkpoint}/restore"))))
            .json(&RestoreCheckpointRequest { dry_run })
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn list_extensions(&self, session: &SessionId) -> Result<SessionExtensions, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/extensions"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn list_project_extensions(&self, project: Option<&ProjectId>) -> Result<SessionExtensions, ClientError> {
        let mut req = self.with_auth(self.client.get(self.url("/v1/extensions")));
        if let Some(project) = project {
            req = req.query(&[("project_id", project.as_str())]);
        }
        let resp = req.send().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn set_mode(&self, session: &SessionId, mode: PermissionMode) -> Result<SetModeResult, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url(&format!("/v1/sessions/{session}/mode"))))
            .json(&json!({ "mode": mode }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn resolve_permission(
        &self,
        session: &SessionId,
        request_id: &PermissionRequestId,
        reply: PermissionReply,
    ) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/permissions/{request_id}"))))
            .json(&reply)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn resolve_memory_proposal(
        &self,
        session: &SessionId,
        proposal_id: &str,
        accepted: bool,
    ) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/memory-proposals/{proposal_id}"))))
            .json(&json!({ "accepted": accepted }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn answer_question(
        &self,
        session: &SessionId,
        question_id: &QuestionId,
        answer: impl Into<String>,
    ) -> Result<(), ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/sessions/{session}/questions/{question_id}"))))
            .json(&json!({ "answer": answer.into() }))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(resp).await?;
        Ok(())
    }

    pub async fn list_plugins(&self) -> Result<Vec<PluginSummary>, ClientError> {
        self.list_plugins_for(None).await
    }

    /// List plugins with their toggle layers and the effective state for `project`.
    pub async fn list_plugins_for(&self, project: Option<&ProjectId>) -> Result<Vec<PluginSummary>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            plugins: Vec<PluginSummary>,
        }
        let resp = self
            .with_auth(self.client.get(self.url(&crate::plugins_path(project))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let body: Body = resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        Ok(body.plugins)
    }

    pub async fn enable_plugin(&self, id: &str) -> Result<PluginSummary, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/plugins/{id}/enable"))))
            .json(&json!({}))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn disable_plugin(&self, id: &str) -> Result<PluginSummary, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/plugins/{id}/disable"))))
            .json(&json!({}))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    /// Set (`Some`) or clear (`None`) a plugin's global override.
    pub async fn set_plugin_global(&self, id: &str, enabled: Option<bool>) -> Result<PluginSummary, ClientError> {
        self.put_json(&format!("/v1/plugins/{id}/global"), json!({ "enabled": enabled })).await
    }

    /// Set (`Some`) or clear (`None`) a plugin's override in one project.
    pub async fn set_project_plugin(
        &self,
        project: &ProjectId,
        id: &str,
        enabled: Option<bool>,
    ) -> Result<PluginSummary, ClientError> {
        self.put_json(&format!("/v1/projects/{project}/plugins/{id}"), json!({ "enabled": enabled })).await
    }

    pub async fn list_skills(&self, project: Option<&ProjectId>) -> Result<Vec<SkillToggleState>, ClientError> {
        let path = project.map_or_else(|| "/v1/skills".to_owned(), |p| format!("/v1/projects/{p}/skills"));
        let resp = self
            .with_auth(self.client.get(self.url(&path)))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn mcp_config(&self) -> Result<kith_protocol::mcp::McpConfig, ClientError> {
        let response = self
            .with_auth(self.client.get(self.url("/v1/mcp")))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(response).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn save_mcp_config(
        &self,
        request: &kith_protocol::mcp::SaveMcpConfig,
    ) -> Result<kith_protocol::mcp::McpConfig, ClientError> {
        let response = self
            .with_auth(self.client.put(self.url("/v1/mcp")))
            .json(request)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        Self::check_response(response).await?.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn set_skill_global(
        &self,
        name: &str,
        enabled: Option<bool>,
    ) -> Result<Vec<SkillToggleState>, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url("/v1/skills")))
            .json(&json!({"name": name, "enabled": enabled}))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn set_project_skill(
        &self,
        project: &ProjectId,
        name: &str,
        enabled: Option<bool>,
    ) -> Result<Vec<SkillToggleState>, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url(&format!("/v1/projects/{project}/skills"))))
            .json(&json!({"name": name, "enabled": enabled}))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    /// Set (`on` / `off`) or clear (`inherit`) a project's sandbox override.
    pub async fn set_project_sandbox(
        &self,
        project: &ProjectId,
        setting: kith_protocol::config::ProjectSandboxSetting,
    ) -> Result<Project, ClientError> {
        self.patch_project(project, json!({ "sandbox": setting })).await
    }

    /// Turn a project's memory layer on or off.
    pub async fn set_project_memory(&self, project: &ProjectId, enabled: bool) -> Result<Project, ClientError> {
        self.patch_project(project, json!({ "memory_enabled": enabled })).await
    }

    /// Set or clear whether a project uses the global memory layer.
    pub async fn set_project_use_global_memory(
        &self,
        project: &ProjectId,
        setting: kith_protocol::config::ProjectSandboxSetting,
    ) -> Result<Project, ClientError> {
        self.patch_project(project, json!({ "use_global_memory": setting })).await
    }

    /// Pin or unpin a project.
    pub async fn set_project_pinned(&self, project: &ProjectId, pinned: bool) -> Result<Project, ClientError> {
        self.patch_project(project, json!({ "pinned": pinned })).await
    }

    async fn patch_project(&self, project: &ProjectId, body: Value) -> Result<Project, ClientError> {
        let resp = self
            .with_auth(self.client.patch(self.url(&format!("/v1/projects/{project}"))))
            .json(&body)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    /// What the next turn would send to the model (`GET /v1/sessions/{id}/context`).
    pub async fn session_context(&self, session: &SessionId) -> Result<SessionContext, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/context"))))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    async fn put_json<T: serde::de::DeserializeOwned>(&self, path: &str, body: Value) -> Result<T, ClientError> {
        let resp = self
            .with_auth(self.client.put(self.url(path)))
            .json(&body)
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    pub async fn reload_plugin(&self, id: &str) -> Result<PluginSummary, ClientError> {
        let resp = self
            .with_auth(self.client.post(self.url(&format!("/v1/plugins/{id}/reload"))))
            .json(&json!({}))
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        resp.json().await.map_err(|e| ClientError::Transport(e.to_string()))
    }

    /// Subscribe to the service-level summary stream (K-230).
    pub async fn subscribe_summary(
        &self,
    ) -> Result<BoxStream<'static, Result<crate::ServiceSummaryEvent, ClientError>>, ClientError> {
        let resp = self
            .with_auth(self.client.get(self.url("/v1/events")))
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .send()
            .await
            .map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;
        let byte_stream = resp.bytes_stream();
        type Pending = VecDeque<Result<crate::ServiceSummaryEvent, ClientError>>;
        let state = (byte_stream, SseDecoder::new(), Pending::new(), false);
        let out = stream::unfold(state, |(mut bytes, mut decoder, mut pending, mut finished)| async move {
            loop {
                if let Some(item) = pending.pop_front() {
                    return Some((item, (bytes, decoder, pending, finished)));
                }
                if finished {
                    return None;
                }
                match bytes.next().await {
                    Some(Ok(chunk)) => {
                        for frame in decoder.push(&chunk) {
                            if let Some(item) = decode_summary(frame) {
                                pending.push_back(item);
                            }
                        }
                    }
                    Some(Err(err)) => {
                        finished = true;
                        return Some((
                            Err(ClientError::Transport(err.to_string())),
                            (bytes, decoder, pending, finished),
                        ));
                    }
                    None => {
                        finished = true;
                        for frame in decoder.finish() {
                            if let Some(item) = decode_summary(frame) {
                                pending.push_back(item);
                            }
                        }
                    }
                }
            }
        });
        Ok(Box::pin(out))
    }

    pub async fn subscribe_events(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<BoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        self.subscribe_session(session, after_seq, None).await
    }

    pub async fn subscribe_from(
        &self,
        session: &SessionId,
        resume: &crate::SessionResume,
    ) -> Result<BoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        self.subscribe_session(session, Some(resume.seq), resume.generation.as_deref()).await
    }

    async fn subscribe_session(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
        generation: Option<&str>,
    ) -> Result<BoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        let mut req = self
            .with_auth(self.client.get(self.url(&format!("/v1/sessions/{session}/events"))))
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if let Some(generation) = generation {
            req = req.query(&[("generation", generation)]);
        }
        if let Some(seq) = after_seq {
            req = req.header("Last-Event-ID", seq.to_string());
        }
        let resp = req.send().await.map_err(|e| ClientError::Transport(e.to_string()))?;
        let resp = Self::check_response(resp).await?;

        let byte_stream = resp.bytes_stream();
        let state = (byte_stream, SseDecoder::new(), VecDeque::<Result<EventEnvelope, ClientError>>::new(), false);
        let out = stream::unfold(state, |(mut bytes, mut decoder, mut pending, mut finished)| async move {
            loop {
                if let Some(item) = pending.pop_front() {
                    return Some((item, (bytes, decoder, pending, finished)));
                }
                if finished {
                    return None;
                }
                match bytes.next().await {
                    Some(Ok(chunk)) => {
                        for frame in decoder.push(&chunk) {
                            pending.push_back(decode_envelope(frame));
                        }
                    }
                    Some(Err(err)) => {
                        finished = true;
                        return Some((
                            Err(ClientError::Transport(err.to_string())),
                            (bytes, decoder, pending, finished),
                        ));
                    }
                    None => {
                        finished = true;
                        for frame in decoder.finish() {
                            pending.push_back(decode_envelope(frame));
                        }
                    }
                }
            }
        });
        Ok(Box::pin(out))
    }
}

#[async_trait(?Send)]
impl Transport for HttpSseTransport {
    async fn send(&self, command: ClientCommand) -> Result<(), ClientError> {
        match command {
            ClientCommand::CreateSession { cwd, model } => {
                self.create_session(CreateSessionOpts { cwd, model, permission_mode: None, expected_project_id: None })
                    .await?;
                Ok(())
            }
            ClientCommand::SendMessage { session_id, text } => {
                self.send_message(&session_id, text).await?;
                Ok(())
            }
            ClientCommand::Steer { session_id, text } => {
                self.steer(&session_id, text, false).await?;
                Ok(())
            }
            ClientCommand::SendNow { session_id, text } => {
                self.steer(&session_id, text, true).await?;
                Ok(())
            }
            ClientCommand::Interrupt { session_id } => {
                self.interrupt(&session_id).await?;
                Ok(())
            }
            ClientCommand::ResolvePermission { session_id, request_id, reply } => {
                self.resolve_permission(&session_id, &request_id, reply).await
            }
            ClientCommand::SetMode { session_id, mode } => {
                self.set_mode(&session_id, mode).await?;
                Ok(())
            }
            ClientCommand::Compact { session_id } => {
                self.compact_session(&session_id).await?;
                Ok(())
            }
            ClientCommand::Fork { session_id, from_entry } => {
                self.fork_session(&session_id, Some(&from_entry)).await?;
                Ok(())
            }
        }
    }

    async fn subscribe(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<BoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        self.subscribe_events(session, after_seq).await
    }
}

fn scope_name(scope: kith_protocol::memory::MemoryScope) -> &'static str {
    match scope {
        kith_protocol::memory::MemoryScope::Global => "global",
        kith_protocol::memory::MemoryScope::Project => "project",
    }
}

fn decode_summary(frame: crate::sse::SseFrame) -> Option<Result<crate::ServiceSummaryEvent, ClientError>> {
    match frame.event.as_deref() {
        Some("sessions") => Some(
            serde_json::from_str::<SummarySessionsWire>(&frame.data)
                .map(|body| crate::ServiceSummaryEvent::Sessions { sessions: body.sessions })
                .map_err(|e| ClientError::Server(e.to_string())),
        ),
        Some("change") => Some(
            serde_json::from_str::<SummaryChangeWire>(&frame.data)
                .map(|change| crate::ServiceSummaryEvent::Change {
                    session_id: change.session_id,
                    kind: change.kind,
                    stop_reason: change.stop_reason,
                })
                .map_err(|e| ClientError::Server(e.to_string())),
        ),
        Some("resync") => Some(Ok(crate::ServiceSummaryEvent::Resync)),
        _ => None,
    }
}

#[derive(serde::Deserialize)]
struct SummaryChangeWire {
    session_id: kith_protocol::ids::SessionId,
    kind: crate::SummaryChangeKind,
    #[serde(default)]
    stop_reason: Option<kith_protocol::event::StopReason>,
}

#[derive(serde::Deserialize)]
struct SummarySessionsWire {
    sessions: Vec<crate::SessionSummary>,
}
