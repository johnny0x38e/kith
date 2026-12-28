//! Browser HTTP and streaming SSE transport.

use crate::RecentLogs;
use std::collections::VecDeque;

use async_trait::async_trait;
use futures::FutureExt as _;
use futures::stream::{self, LocalBoxStream};
use js_sys::{Reflect, Uint8Array};
use kith_protocol::auth::{DeviceTokenSummary, IssueDeviceTokenRequest, IssuedDeviceToken};
use kith_protocol::checkpoint::{CheckpointSummary, RestoreCheckpointResult};
use kith_protocol::command::{BusyMode, ClientCommand, QueueAction, QueuedMessage};
use kith_protocol::event::EventEnvelope;
use kith_protocol::extensions::SessionExtensions;
use kith_protocol::ids::{CheckpointId, EntryId, PermissionRequestId, ProjectId, QuestionId, RuleId, SessionId};
use kith_protocol::message::ImageAttachment;
use kith_protocol::model::Project;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, ReadableStreamDefaultReader, Request, RequestCredentials, RequestInit, Response, VisibilityState,
};

use crate::http_command::command_request;
use crate::sse::{SseDecoder, decode_envelope};
use crate::{
    AuthMethods, ClientError, CompactResult, CreateSessionOpts, CreatedSession, DaemonVersion, Endpoint,
    InterruptResult, PluginSummary, SendResult, SessionSnapshot, SessionSummary, SetModeResult, SkillToggleState,
    Transport,
};
use kith_protocol::context::SessionContext;
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRule};
use kith_protocol::provider::{ProviderSettings, ProviderTestResult, SaveProviderRequest};
use kith_protocol::usage::UsageReport;

/// Browser transport using fetch and a streaming response body.
#[derive(Clone)]
pub struct FetchSse {
    endpoint: Endpoint,
}

fn js_error(error: JsValue) -> ClientError {
    ClientError::Transport(error.as_string().unwrap_or_else(|| format!("{error:?}")))
}

impl FetchSse {
    pub async fn turn_files(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::files::TurnFileResult>, ClientError> {
        let path = format!("/v1/sessions/{session}/turn-files");
        self.json("GET", &path, None).await
    }

    pub async fn turn_file_content(
        &self,
        session: &SessionId,
        turn: u32,
        file_path: &str,
    ) -> Result<Option<kith_protocol::files::TurnFileContent>, ClientError> {
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        params.append("path", file_path);
        let query: String = params.to_string().into();
        let path = format!("/v1/sessions/{session}/turn-files/{turn}?{query}");
        self.json("GET", &path, None).await
    }

    pub async fn git_status(
        &self,
        session: &SessionId,
    ) -> Result<Option<kith_protocol::files::GitStatus>, ClientError> {
        let path = format!("/v1/sessions/{session}/git-status");
        self.json("GET", &path, None).await
    }

    pub async fn project_git_status(
        &self,
        project: &ProjectId,
    ) -> Result<Option<kith_protocol::files::GitStatus>, ClientError> {
        let path = format!("/v1/projects/{project}/git-status");
        self.json("GET", &path, None).await
    }

    pub async fn git_diff(
        &self,
        session: &SessionId,
        file_path: &str,
        staged: bool,
    ) -> Result<Option<kith_protocol::files::GitDiff>, ClientError> {
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        params.append("path", file_path);
        params.append("staged", if staged { "true" } else { "false" });
        let query: String = params.to_string().into();
        let path = format!("/v1/sessions/{session}/git-diff?{query}");
        self.json("GET", &path, None).await
    }

    pub fn new(endpoint: Endpoint) -> Self {
        Self { endpoint }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    async fn json<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>) -> Result<T, ClientError> {
        let response = self.request(method, path, body, None, None).await?;
        let text = JsFuture::from(response.text().map_err(js_error)?).await.map_err(js_error)?;
        let text = text.as_string().ok_or_else(|| ClientError::Transport("invalid response text".into()))?;
        serde_json::from_str(&text).map_err(|error| ClientError::Transport(error.to_string()))
    }

    pub async fn list_services(&self) -> Result<Vec<kith_protocol::services::SavedServiceSummary>, ClientError> {
        let resp: kith_protocol::services::SavedServicesResponse = self.json("GET", "/v1/services", None).await?;
        Ok(resp.services)
    }

    pub async fn create_service(
        &self,
        req: &kith_protocol::services::SaveServiceRequest,
    ) -> Result<kith_protocol::services::SavedServiceSummary, ClientError> {
        let body = serde_json::to_value(req).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("POST", "/v1/services", Some(body)).await
    }

    pub async fn update_service(
        &self,
        id: &str,
        req: &kith_protocol::services::SaveServiceRequest,
    ) -> Result<kith_protocol::services::SavedServiceSummary, ClientError> {
        let body = serde_json::to_value(req).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("PUT", &format!("/v1/services/{id}"), Some(body)).await
    }

    pub async fn delete_service(&self, id: &str) -> Result<(), ClientError> {
        self.request("DELETE", &format!("/v1/services/{id}"), None, None, None).await?;
        Ok(())
    }

    pub async fn test_service(
        &self,
        req: &kith_protocol::services::TestServiceRequest,
    ) -> Result<kith_protocol::services::ServiceTestResult, ClientError> {
        let body = serde_json::to_value(req).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("POST", "/v1/services/test", Some(body)).await
    }

    pub async fn healthz(&self) -> Result<(), ClientError> {
        self.request("GET", "/healthz", None, None, None).await?;
        Ok(())
    }

    pub async fn list_projects(&self) -> Result<Vec<Project>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            projects: Vec<Project>,
        }
        let body: Body = self.json("GET", "/v1/projects", None).await?;
        Ok(body.projects)
    }

    pub async fn browse(
        &self,
        req: &kith_protocol::files::Browse,
    ) -> Result<kith_protocol::files::Contents, ClientError> {
        let body = serde_json::to_value(req).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("POST", "/v1/browse", Some(body)).await
    }

    /// Upload a file into the session workspace (`POST /v1/sessions/{id}/upload?name=…`).
    pub async fn upload_file(
        &self,
        session: &SessionId,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<kith_protocol::files::UploadFileResult, ClientError> {
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        params.append("name", name);
        let query: String = params.to_string().into();
        let path = format!("/v1/sessions/{session}/upload?{query}");
        let init = RequestInit::new();
        init.set_method("POST");
        init.set_credentials(RequestCredentials::Include);
        let array = Uint8Array::from(bytes.as_slice());
        init.set_body(&array);
        let base = self.endpoint.base_url.trim_end_matches('/');
        let request = Request::new_with_str_and_init(&format!("{base}{path}"), &init).map_err(js_error)?;
        request.headers().set("Content-Type", "application/octet-stream").map_err(js_error)?;
        if let Some(token) = self.endpoint.token.as_deref().filter(|token| !token.is_empty()) {
            request.headers().set("Authorization", &format!("Bearer {token}")).map_err(js_error)?;
        }
        let window = web_sys::window().ok_or_else(|| ClientError::Transport("window is unavailable".into()))?;
        let response = JsFuture::from(window.fetch_with_request(&request)).await.map_err(js_error)?;
        let response: Response = response.dyn_into().map_err(js_error)?;
        if !response.ok() {
            let status = response.status();
            let body = match response.text() {
                Ok(text) => JsFuture::from(text).await.ok().and_then(|text| text.as_string()).unwrap_or_default(),
                Err(_) => String::new(),
            };
            return Err(crate::parse_api_error(status, &body));
        }
        let text = JsFuture::from(response.text().map_err(js_error)?).await.map_err(js_error)?;
        let text = text.as_string().ok_or_else(|| ClientError::Transport("invalid response text".into()))?;
        serde_json::from_str(&text).map_err(|error| ClientError::Transport(error.to_string()))
    }

    /// Register a project directory on the kithd machine (`POST /v1/projects`).
    pub async fn add_project(&self, path: &str) -> Result<Project, ClientError> {
        self.json("POST", "/v1/projects", Some(serde_json::json!({ "path": path }))).await
    }

    pub async fn delete_project(&self, project: &ProjectId) -> Result<(), ClientError> {
        self.request("DELETE", &format!("/v1/projects/{project}"), None, None, None).await?;
        Ok(())
    }

    pub async fn config(&self) -> Result<kith_protocol::config::Config, ClientError> {
        self.json("GET", "/v1/config", None).await
    }

    pub async fn web_search_settings(&self) -> Result<kith_protocol::config::WebSearchSettings, ClientError> {
        self.json("GET", "/v1/search/config", None).await
    }

    pub async fn save_web_search_settings(
        &self,
        req: &kith_protocol::config::SaveWebSearchRequest,
    ) -> Result<kith_protocol::config::WebSearchSettings, ClientError> {
        let body = serde_json::to_value(req).map_err(|e| ClientError::Transport(e.to_string()))?;
        self.json("PUT", "/v1/search/config", Some(body)).await
    }

    pub async fn select_model(&self, session: &SessionId, provider: &str, model: &str) -> Result<(), ClientError> {
        self.request(
            "PATCH",
            &format!("/v1/sessions/{session}"),
            Some(json!({ "provider": provider, "model": model })),
            None,
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn rename_session(&self, session: &SessionId, title: &str) -> Result<(), ClientError> {
        self.request("PATCH", &format!("/v1/sessions/{session}"), Some(json!({ "title": title })), None, None).await?;
        Ok(())
    }

    pub async fn regenerate_session_title(&self, session: &SessionId) -> Result<(), ClientError> {
        self.request("POST", &format!("/v1/sessions/{session}/regenerate-title"), None, None, None).await?;
        Ok(())
    }

    pub async fn set_session_archived(&self, session: &SessionId, archived: bool) -> Result<(), ClientError> {
        self.request("PATCH", &format!("/v1/sessions/{session}"), Some(json!({ "archived": archived })), None, None)
            .await?;
        Ok(())
    }

    pub async fn set_session_pinned(&self, session: &SessionId, pinned: bool) -> Result<(), ClientError> {
        self.request("PATCH", &format!("/v1/sessions/{session}"), Some(json!({ "pinned": pinned })), None, None)
            .await?;
        Ok(())
    }

    pub async fn delete_session(&self, session: &SessionId) -> Result<(), ClientError> {
        self.request("DELETE", &format!("/v1/sessions/{session}"), None, None, None).await?;
        Ok(())
    }

    pub async fn list_memories(
        &self,
        scope: kith_protocol::memory::MemoryScope,
        project: Option<&ProjectId>,
    ) -> Result<Vec<kith_protocol::memory::MemoryRecord>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            memories: Vec<kith_protocol::memory::MemoryRecord>,
        }
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        params.append(
            "scope",
            match scope {
                kith_protocol::memory::MemoryScope::Global => "global",
                kith_protocol::memory::MemoryScope::Project => "project",
            },
        );
        if let Some(project) = project {
            params.append("project_id", project.as_str());
        }
        let query: String = params.to_string().into();
        let body: Body = self.json("GET", &format!("/v1/memory?{query}"), None).await?;
        Ok(body.memories)
    }

    pub async fn version(&self) -> Result<DaemonVersion, ClientError> {
        self.json("GET", "/v1/version", None).await
    }

    pub async fn issue_login_code(
        &self,
        origin: &str,
        share: bool,
    ) -> Result<kith_protocol::auth::IssuedLoginCode, ClientError> {
        self.json("POST", "/v1/auth/login-code", Some(json!({"origin": origin.trim_end_matches('/'), "share": share})))
            .await
    }

    pub async fn remote_access(&self) -> Result<kith_protocol::remote::RemoteAccessStatus, ClientError> {
        self.json("GET", "/v1/remote", None).await
    }

    pub async fn update_remote_access(
        &self,
        req: &kith_protocol::remote::UpdateRemoteAccessRequest,
    ) -> Result<kith_protocol::remote::RemoteAccessStatus, ClientError> {
        let body = serde_json::to_value(req).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("PUT", "/v1/remote", Some(body)).await
    }

    pub async fn update_memory(&self, id: &str, content: &str) -> Result<(), ClientError> {
        self.request("PATCH", &format!("/v1/memory/{id}"), Some(json!({"content": content})), None, None).await?;
        Ok(())
    }

    pub async fn delete_memory(&self, id: &str) -> Result<(), ClientError> {
        self.request("DELETE", &format!("/v1/memory/{id}"), None, None, None).await?;
        Ok(())
    }

    pub async fn recent_logs(&self, limit: usize) -> Result<RecentLogs, ClientError> {
        self.json("GET", &format!("/v1/logs?limit={limit}"), None).await
    }

    pub async fn usage_report(
        &self,
        session_id: Option<&SessionId>,
        project_id: Option<&ProjectId>,
    ) -> Result<UsageReport, ClientError> {
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        if let Some(session) = session_id {
            params.append("session_id", session.as_str());
        }
        if let Some(project) = project_id {
            params.append("project_id", project.as_str());
        }
        let query: String = params.to_string().into();
        let path = if query.is_empty() { "/v1/usage".to_owned() } else { format!("/v1/usage?{query}") };
        self.json("GET", &path, None).await
    }

    pub async fn list_artifacts(
        &self,
        session_id: Option<&SessionId>,
        project_id: Option<&ProjectId>,
        kind: Option<kith_protocol::artifact::ArtifactKind>,
        limit: Option<usize>,
    ) -> Result<Vec<kith_protocol::artifact::Artifact>, ClientError> {
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        if let Some(session) = session_id {
            params.append("session_id", session.as_str());
        }
        if let Some(project) = project_id {
            params.append("project_id", project.as_str());
        }
        if let Some(kind) = kind {
            params.append("kind", kind.as_str());
        }
        if let Some(limit) = limit {
            params.append("limit", &limit.to_string());
        }
        let query: String = params.to_string().into();
        let path = if query.is_empty() { "/v1/artifacts".to_owned() } else { format!("/v1/artifacts?{query}") };
        let body: kith_protocol::artifact::ArtifactListResponse = self.json("GET", &path, None).await?;
        Ok(body.artifacts)
    }

    pub async fn list_session_artifacts(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::artifact::Artifact>, ClientError> {
        let path = format!("/v1/sessions/{session}/artifacts");
        let body: kith_protocol::artifact::ArtifactListResponse = self.json("GET", &path, None).await?;
        Ok(body.artifacts)
    }

    pub async fn artifact_content(
        &self,
        id: &kith_protocol::ids::ArtifactId,
        fallback_name: &str,
    ) -> Result<kith_protocol::artifact::ArtifactContent, ClientError> {
        let path = format!("/v1/artifacts/{id}/content");
        let resp = self.request("GET", &path, None, None, None).await?;
        let headers = resp.headers();
        let media_type =
            headers.get("content-type").ok().flatten().unwrap_or_else(|| "application/octet-stream".to_owned());
        let file_name = headers
            .get("content-disposition")
            .ok()
            .flatten()
            .and_then(|v| crate::parse_disposition_filename(&v))
            .unwrap_or_else(|| fallback_name.to_owned());
        let buffer = JsFuture::from(resp.array_buffer().map_err(js_error)?).await.map_err(js_error)?;
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        Ok(kith_protocol::artifact::ArtifactContent { artifact_id: id.clone(), media_type, file_name, bytes })
    }

    pub async fn provider_settings(&self) -> Result<ProviderSettings, ClientError> {
        self.json("GET", "/v1/providers", None).await
    }

    pub async fn logout_chatgpt(&self) -> Result<bool, ClientError> {
        self.json("POST", "/v1/providers/openai/logout", None).await
    }

    pub async fn refresh_provider_models(&self, provider: &str) -> Result<ProviderSettings, ClientError> {
        self.json("POST", "/v1/providers/models/refresh", Some(serde_json::json!({"provider": provider}))).await
    }

    pub async fn save_provider(&self, request: &SaveProviderRequest) -> Result<ProviderSettings, ClientError> {
        let body = serde_json::to_value(request).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("PUT", "/v1/providers", Some(body)).await
    }

    pub async fn delete_provider(&self, id: &str) -> Result<ProviderSettings, ClientError> {
        self.json("DELETE", &format!("/v1/providers/{id}"), None).await
    }

    pub async fn test_provider(&self, request: &SaveProviderRequest) -> Result<ProviderTestResult, ClientError> {
        let body = serde_json::to_value(request).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("POST", "/v1/providers/test", Some(body)).await
    }

    pub async fn list_rules(&self) -> Result<Vec<PermissionRule>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            rules: Vec<PermissionRule>,
        }
        let body: Body = self.json("GET", "/v1/rules", None).await?;
        Ok(body.rules)
    }

    pub async fn save_rule(
        &self,
        id: Option<&RuleId>,
        input: &kith_protocol::permission::RuleInput,
    ) -> Result<PermissionRule, ClientError> {
        let (method, path) = match id {
            Some(id) => ("PUT", format!("/v1/rules/{id}")),
            None => ("POST", "/v1/rules".to_owned()),
        };
        self.json(method, &path, Some(json!(input))).await
    }

    pub async fn delete_rule(&self, id: &RuleId) -> Result<(), ClientError> {
        self.request("DELETE", &format!("/v1/rules/{id}"), None, None, None).await?;
        Ok(())
    }

    pub async fn save_config(
        &self,
        request: &kith_protocol::config::SaveConfigRequest,
    ) -> Result<kith_protocol::config::Config, ClientError> {
        let body = serde_json::to_value(request).map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("PUT", "/v1/config", Some(body)).await
    }

    pub async fn create_session(&self, opts: CreateSessionOpts) -> Result<CreatedSession, ClientError> {
        let body = serde_json::to_value(opts).map_err(|error| ClientError::Transport(error.to_string()))?;
        self.json("POST", "/v1/sessions", Some(body)).await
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
        #[derive(serde::Deserialize)]
        struct Body {
            sessions: Vec<SessionSummary>,
        }
        let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
        if let Some(project_id) = project_id {
            params.append("project_id", project_id.as_str());
        }
        if include_archived {
            params.append("include_archived", "true");
        }
        if let Some(limit) = limit {
            params.append("limit", &limit.to_string());
        }
        let query: String = params.to_string().into();
        let path = if query.is_empty() { "/v1/sessions".to_owned() } else { format!("/v1/sessions?{query}") };
        let body: Body = self.json("GET", &path, None).await?;
        Ok(body.sessions)
    }

    /// Fetch the session snapshot with a `SESSION_LOAD_TIMEOUT` deadline on the whole request (K-260).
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

    async fn session_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let controller = AbortController::new().map_err(js_error)?;
        let signal = controller.signal();
        let timed_out = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = timed_out.clone();
        let abort = {
            let controller = controller.clone();
            let callback = wasm_bindgen::closure::Closure::once_into_js(move || {
                flag.set(true);
                controller.abort();
            });
            web_sys::window().and_then(|window| {
                window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        callback.unchecked_ref(),
                        crate::SESSION_LOAD_TIMEOUT.as_millis() as i32,
                    )
                    .ok()
            })
        };
        let result = async {
            let response = self.request("GET", path, None, None, Some(&signal)).await?;
            let text = JsFuture::from(response.text().map_err(js_error)?).await.map_err(js_error)?;
            let text = text.as_string().ok_or_else(|| ClientError::Transport("invalid response text".into()))?;
            serde_json::from_str(&text).map_err(|error| ClientError::Transport(error.to_string()))
        }
        .await;
        if let (Some(window), Some(handle)) = (web_sys::window(), abort) {
            window.clear_timeout_with_handle(handle);
        }
        if timed_out.get() { Err(ClientError::Timeout) } else { result }
    }

    pub async fn send_with_mode(
        &self,
        session: &SessionId,
        text: String,
        mode: BusyMode,
    ) -> Result<SendResult, ClientError> {
        let path = format!("/v1/sessions/{session}/messages");
        let body = json!({"text":text,"busy_mode":mode});
        self.json("POST", &path, Some(body)).await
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
        self.json("POST", &path, Some(body)).await
    }

    pub async fn list_queued(&self, session: &SessionId) -> Result<Vec<QueuedMessage>, ClientError> {
        let path = format!("/v1/sessions/{session}/queue");
        self.json("GET", &path, None).await
    }

    pub async fn update_queued(
        &self,
        session: &SessionId,
        row: i64,
        action: QueueAction,
    ) -> Result<Vec<QueuedMessage>, ClientError> {
        let path = format!("/v1/sessions/{session}/queue/{row}");
        self.json("PATCH", &path, Some(json!(action))).await
    }

    pub async fn send_message(&self, session: &SessionId, text: impl Into<String>) -> Result<SendResult, ClientError> {
        self.json("POST", &format!("/v1/sessions/{session}/messages"), Some(json!({ "text": text.into() }))).await
    }

    pub async fn set_mode(&self, session: &SessionId, mode: PermissionMode) -> Result<SetModeResult, ClientError> {
        self.json("PUT", &format!("/v1/sessions/{session}/mode"), Some(json!({ "mode": mode }))).await
    }

    /// Set (`on` / `off`) or clear (`inherit`) a project's sandbox override.
    pub async fn set_project_sandbox(
        &self,
        project: &ProjectId,
        setting: kith_protocol::config::ProjectSandboxSetting,
    ) -> Result<Project, ClientError> {
        self.json("PATCH", &format!("/v1/projects/{project}"), Some(json!({ "sandbox": setting }))).await
    }

    pub async fn set_project_memory(&self, project: &ProjectId, enabled: bool) -> Result<Project, ClientError> {
        self.json("PATCH", &format!("/v1/projects/{project}"), Some(json!({ "memory_enabled": enabled }))).await
    }

    pub async fn set_project_use_global_memory(
        &self,
        project: &ProjectId,
        setting: kith_protocol::config::ProjectSandboxSetting,
    ) -> Result<Project, ClientError> {
        self.json("PATCH", &format!("/v1/projects/{project}"), Some(json!({ "use_global_memory": setting }))).await
    }

    pub async fn set_project_pinned(&self, project: &ProjectId, pinned: bool) -> Result<Project, ClientError> {
        self.json("PATCH", &format!("/v1/projects/{project}"), Some(json!({ "pinned": pinned }))).await
    }

    pub async fn session_context(&self, session: &SessionId) -> Result<SessionContext, ClientError> {
        self.json("GET", &format!("/v1/sessions/{session}/context"), None).await
    }

    pub async fn list_plugins_for(&self, project: Option<&ProjectId>) -> Result<Vec<PluginSummary>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            plugins: Vec<PluginSummary>,
        }
        let body: Body = self.json("GET", &crate::plugins_path(project), None).await?;
        Ok(body.plugins)
    }

    pub async fn set_plugin_global(&self, id: &str, enabled: Option<bool>) -> Result<PluginSummary, ClientError> {
        self.json("PUT", &format!("/v1/plugins/{id}/global"), Some(json!({ "enabled": enabled }))).await
    }

    pub async fn set_project_plugin(
        &self,
        project: &ProjectId,
        id: &str,
        enabled: Option<bool>,
    ) -> Result<PluginSummary, ClientError> {
        self.json("PUT", &format!("/v1/projects/{project}/plugins/{id}"), Some(json!({ "enabled": enabled }))).await
    }

    pub async fn list_skills(&self, project: Option<&ProjectId>) -> Result<Vec<SkillToggleState>, ClientError> {
        let path = project.map_or_else(|| "/v1/skills".to_owned(), |p| format!("/v1/projects/{p}/skills"));
        self.json("GET", &path, None).await
    }

    pub async fn mcp_config(&self) -> Result<kith_protocol::mcp::McpConfig, ClientError> {
        self.json("GET", "/v1/mcp", None).await
    }

    pub async fn save_mcp_config(
        &self,
        request: &kith_protocol::mcp::SaveMcpConfig,
    ) -> Result<kith_protocol::mcp::McpConfig, ClientError> {
        self.json("PUT", "/v1/mcp", Some(json!(request))).await
    }

    pub async fn set_skill_global(
        &self,
        name: &str,
        enabled: Option<bool>,
    ) -> Result<Vec<SkillToggleState>, ClientError> {
        self.json("PUT", "/v1/skills", Some(json!({"name": name, "enabled": enabled}))).await
    }

    pub async fn set_project_skill(
        &self,
        project: &ProjectId,
        name: &str,
        enabled: Option<bool>,
    ) -> Result<Vec<SkillToggleState>, ClientError> {
        self.json("PUT", &format!("/v1/projects/{project}/skills"), Some(json!({"name": name, "enabled": enabled})))
            .await
    }

    pub async fn logout(&self) -> Result<(), ClientError> {
        self.request("DELETE", "/v1/auth/session", None, None, None).await?;
        Ok(())
    }

    pub async fn auth_methods(&self) -> Result<AuthMethods, ClientError> {
        self.json("GET", "/v1/auth/methods", None).await
    }

    pub async fn set_owner_password(&self, password: &str) -> Result<(), ClientError> {
        self.request("PUT", "/v1/auth/password", Some(json!({ "password": password })), None, None).await?;
        Ok(())
    }

    pub async fn clear_owner_password(&self) -> Result<(), ClientError> {
        self.request("DELETE", "/v1/auth/password", None, None, None).await?;
        Ok(())
    }

    pub async fn list_devices(&self) -> Result<Vec<DeviceTokenSummary>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Body {
            devices: Vec<DeviceTokenSummary>,
        }
        let body: Body = self.json("GET", "/v1/auth/devices", None).await?;
        Ok(body.devices)
    }

    pub async fn create_device(
        &self,
        label: impl Into<String>,
        expires_in_days: Option<u64>,
    ) -> Result<IssuedDeviceToken, ClientError> {
        let body = serde_json::to_value(IssueDeviceTokenRequest {
            label: label.into(),
            expires_in_days,
            expires_in_hours: None,
        })
        .map_err(|err| ClientError::Transport(err.to_string()))?;
        self.json("POST", "/v1/auth/devices", Some(body)).await
    }

    pub async fn revoke_device(&self, id: &str) -> Result<(), ClientError> {
        self.request("DELETE", &format!("/v1/auth/devices/{id}"), None, None, None).await?;
        Ok(())
    }

    pub async fn resolve_permission(
        &self,
        session: &SessionId,
        request_id: &PermissionRequestId,
        reply: PermissionReply,
    ) -> Result<(), ClientError> {
        let body = serde_json::to_value(reply).map_err(|error| ClientError::Transport(error.to_string()))?;
        self.request("POST", &format!("/v1/sessions/{session}/permissions/{request_id}"), Some(body), None, None)
            .await?;
        Ok(())
    }

    pub async fn resolve_memory_proposal(
        &self,
        session: &SessionId,
        proposal_id: &str,
        accepted: bool,
    ) -> Result<(), ClientError> {
        self.request(
            "POST",
            &format!("/v1/sessions/{session}/memory-proposals/{proposal_id}"),
            Some(json!({ "accepted": accepted })),
            None,
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn answer_question(
        &self,
        session: &SessionId,
        question_id: &QuestionId,
        answer: impl Into<String>,
    ) -> Result<(), ClientError> {
        self.request(
            "POST",
            &format!("/v1/sessions/{session}/questions/{question_id}"),
            Some(json!({ "answer": answer.into() })),
            None,
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn interrupt(&self, session: &SessionId) -> Result<InterruptResult, ClientError> {
        self.json("POST", &format!("/v1/sessions/{session}/interrupt"), None).await
    }

    pub async fn compact_session(&self, session: &SessionId) -> Result<CompactResult, ClientError> {
        self.json("POST", &format!("/v1/sessions/{session}/compact"), None).await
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
        self.json(
            "POST",
            &format!("/v1/sessions/{session}/fork"),
            Some(json!({ "from_entry": from_entry, "before": before })),
        )
        .await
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
        let _: serde_json::Value = self.json("POST", &format!("/v1/sessions/{session}/edit"), Some(body)).await?;
        Ok(())
    }

    pub async fn list_checkpoints(&self, session: &SessionId) -> Result<Vec<CheckpointSummary>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Resp {
            checkpoints: Vec<CheckpointSummary>,
        }
        let resp: Resp = self.json("GET", &format!("/v1/sessions/{session}/checkpoints"), None).await?;
        Ok(resp.checkpoints)
    }

    pub async fn list_shell_jobs(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::event::ShellJobView>, ClientError> {
        let body: kith_protocol::event::ShellJobList =
            self.json("GET", &format!("/v1/sessions/{session}/jobs"), None).await?;
        Ok(body.jobs)
    }

    pub async fn stop_shell_job(
        &self,
        session: &SessionId,
        job: &str,
    ) -> Result<kith_protocol::event::ShellJob, ClientError> {
        self.json("POST", &format!("/v1/sessions/{session}/jobs/{job}/stop"), None).await
    }

    pub async fn list_subagents(
        &self,
        session: &SessionId,
    ) -> Result<Vec<kith_protocol::event::SubagentTask>, ClientError> {
        let body: kith_protocol::event::SubagentTaskList =
            self.json("GET", &format!("/v1/sessions/{session}/subagents"), None).await?;
        Ok(body.tasks)
    }

    pub async fn stop_subagent(
        &self,
        session: &SessionId,
        child: &SessionId,
    ) -> Result<kith_protocol::event::SubagentStopResult, ClientError> {
        self.json("POST", &format!("/v1/sessions/{session}/subagents/{child}/stop"), None).await
    }

    pub async fn subagent_detail(
        &self,
        session: &SessionId,
        child: &SessionId,
    ) -> Result<kith_protocol::event::SubagentDetail, ClientError> {
        self.json("GET", &format!("/v1/sessions/{session}/subagents/{child}"), None).await
    }

    pub async fn restore_checkpoint(
        &self,
        session: &SessionId,
        checkpoint: &CheckpointId,
        dry_run: bool,
    ) -> Result<RestoreCheckpointResult, ClientError> {
        self.json(
            "POST",
            &format!("/v1/sessions/{session}/checkpoints/{checkpoint}/restore"),
            Some(json!({ "dry_run": dry_run })),
        )
        .await
    }

    pub async fn list_extensions(&self, session: &SessionId) -> Result<SessionExtensions, ClientError> {
        self.json("GET", &format!("/v1/sessions/{session}/extensions"), None).await
    }

    pub async fn list_project_extensions(&self, project: Option<&ProjectId>) -> Result<SessionExtensions, ClientError> {
        let path = match project {
            Some(project) => {
                let params = web_sys::UrlSearchParams::new().map_err(js_error)?;
                params.append("project_id", project.as_str());
                let query: String = params.to_string().into();
                format!("/v1/extensions?{query}")
            }
            None => "/v1/extensions".to_owned(),
        };
        self.json("GET", &path, None).await
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        after_seq: Option<u64>,
        signal: Option<&web_sys::AbortSignal>,
    ) -> Result<Response, ClientError> {
        let init = RequestInit::new();
        init.set_method(method);
        init.set_credentials(RequestCredentials::Include);
        if let Some(signal) = signal {
            init.set_signal(Some(signal));
        }
        let body_text = body.map(|value| value.to_string());
        if let Some(body) = &body_text {
            init.set_body(&JsValue::from_str(body));
        }
        let base = self.endpoint.base_url.trim_end_matches('/');
        let request = Request::new_with_str_and_init(&format!("{base}{path}"), &init).map_err(js_error)?;
        if body_text.is_some() {
            request.headers().set("Content-Type", "application/json").map_err(js_error)?;
        }
        if let Some(token) = self.endpoint.token.as_deref().filter(|token| !token.is_empty()) {
            request.headers().set("Authorization", &format!("Bearer {token}")).map_err(js_error)?;
        }
        if path.split('?').next().is_some_and(|path| path.ends_with("/events")) {
            request.headers().set("Accept", "text/event-stream").map_err(js_error)?;
            if let Some(seq) = after_seq {
                request.headers().set("Last-Event-ID", &seq.to_string()).map_err(js_error)?;
            }
        }
        let window = web_sys::window().ok_or_else(|| ClientError::Transport("window is unavailable".into()))?;
        let response = JsFuture::from(window.fetch_with_request(&request)).await.map_err(js_error)?;
        let response: Response = response.dyn_into().map_err(js_error)?;
        if response.ok() {
            return Ok(response);
        }
        let status = response.status();
        let body = match response.text() {
            Ok(text) => JsFuture::from(text).await.ok().and_then(|text| text.as_string()).unwrap_or_default(),
            Err(_) => String::new(),
        };
        Err(crate::parse_api_error(status, &body))
    }
}

/// Foreground idle limit for an SSE stream. The server sends a keep-alive comment every 15 s, so a
/// visible page that receives no bytes for this long holds a dead (half-open) connection.
const STREAM_IDLE_TIMEOUT_MS: f64 = 45_000.;

fn now_ms() -> f64 {
    js_sys::Date::now()
}

fn page_visible() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .is_none_or(|document| document.visibility_state() == VisibilityState::Visible)
}

/// Resolves after `ms` milliseconds using the browser timer.
async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = JsFuture::from(promise).await;
}

struct Subscription {
    reader: ReadableStreamDefaultReader,
    controller: AbortController,
    decoder: SseDecoder,
    pending: VecDeque<Result<EventEnvelope, ClientError>>,
    finished: bool,
    /// Browser time (`Date.now()`) of the last received bytes, including keep-alive comments.
    last_activity_ms: f64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.controller.abort();
    }
}

#[async_trait(?Send)]
impl Transport for FetchSse {
    async fn send(&self, command: ClientCommand) -> Result<(), ClientError> {
        let (method, path, body) = command_request(command)?;
        self.request(method, &path, body, None, None).await?;
        Ok(())
    }

    async fn subscribe(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<LocalBoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        self.subscribe_session(session, after_seq, None).await
    }
}

impl FetchSse {
    pub async fn subscribe_from(
        &self,
        session: &SessionId,
        resume: &crate::SessionResume,
    ) -> Result<LocalBoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        self.subscribe_session(session, Some(resume.seq), resume.generation.as_deref()).await
    }

    async fn subscribe_session(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
        generation: Option<&str>,
    ) -> Result<LocalBoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        let controller = AbortController::new().map_err(js_error)?;
        let path = match generation {
            Some(generation) => format!("/v1/sessions/{session}/events?generation={generation}"),
            None => format!("/v1/sessions/{session}/events"),
        };
        let response = self.request("GET", &path, None, after_seq, Some(&controller.signal())).await?;
        let body = response.body().ok_or_else(|| ClientError::Transport("response body is unavailable".into()))?;
        let reader =
            body.get_reader().dyn_into::<ReadableStreamDefaultReader>().map_err(|error| js_error(error.into()))?;
        let state = Subscription {
            reader,
            controller,
            decoder: SseDecoder::new(),
            pending: VecDeque::new(),
            finished: false,
            last_activity_ms: now_ms(),
        };
        Ok(Box::pin(stream::unfold(state, |mut state| async move {
            loop {
                if let Some(event) = state.pending.pop_front() {
                    return Some((event, state));
                }
                if state.finished {
                    return None;
                }
                let read = JsFuture::from(state.reader.read()).fuse();
                futures::pin_mut!(read);
                let chunk = loop {
                    let idle_ms = now_ms() - state.last_activity_ms;
                    let wait_ms = (STREAM_IDLE_TIMEOUT_MS - idle_ms).max(1_000.) as i32;
                    let timer = sleep_ms(wait_ms).fuse();
                    futures::pin_mut!(timer);
                    let timed_out = futures::select! {
                        result = read => break Some(result),
                        () = timer => true,
                    };
                    if timed_out && page_visible() && now_ms() - state.last_activity_ms >= STREAM_IDLE_TIMEOUT_MS {
                        break None;
                    }
                };
                let Some(read_result) = chunk else {
                    state.controller.abort();
                    state.finished = true;
                    state.pending.push_back(Err(ClientError::Transport("event stream idle; reconnecting".into())));
                    continue;
                };
                match read_result {
                    Ok(result) => {
                        state.last_activity_ms = now_ms();
                        let done = Reflect::get(&result, &JsValue::from_str("done"))
                            .ok()
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if done {
                            state.finished = true;
                            state.pending.extend(state.decoder.finish().into_iter().map(decode_envelope));
                        } else {
                            match Reflect::get(&result, &JsValue::from_str("value")) {
                                Ok(value) if value.is_instance_of::<Uint8Array>() => {
                                    let bytes = Uint8Array::new(&value).to_vec();
                                    state.pending.extend(state.decoder.push(&bytes).into_iter().map(decode_envelope));
                                }
                                Ok(_) => {
                                    state.finished = true;
                                    state
                                        .pending
                                        .push_back(Err(ClientError::Transport("invalid fetch stream chunk".into())));
                                }
                                Err(error) => {
                                    state.finished = true;
                                    state.pending.push_back(Err(js_error(error)));
                                }
                            }
                        }
                    }
                    Err(error) => {
                        state.finished = true;
                        state.pending.push_back(Err(js_error(error)));
                    }
                }
            }
        })))
    }
}
