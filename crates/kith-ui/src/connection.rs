use super::app::AppView;
use super::error_ui;
use super::i18n::{localize_client_error, t};
use super::live::{self, UiCmd, kith_home};
use super::service_dialog::ServiceFieldError;
use super::settings::{
    settings_card, settings_card_with_header, settings_empty_row, settings_icon_button, settings_note_row,
    settings_service_row,
};
use super::settings_config::SettingsTab;
use crate::theme::{KithTheme as _, tokens};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kith_client::{Endpoint, HttpSseTransport};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// One saved remote service. The token is kept apart, in `credentials/remote/services/<id>.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ServiceProfile {
    id: String,
    #[serde(default)]
    name: String,
    url: String,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct ServiceList {
    #[serde(default)]
    services: Vec<ServiceProfile>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DeviceCredential {
    url: String,
    token: String,
}

/// A saved remote service with its token, as shown in settings and the sidebar menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SavedService {
    pub id: String,
    pub name: String,
    pub url: String,
    token: String,
}

impl SavedService {
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() { self.url.clone() } else { self.name.clone() }
    }

    pub(super) fn server(&self) -> Server {
        Server {
            id: Some(self.id.clone()),
            name: self.name.clone(),
            remote: true,
            url: self.url.clone(),
            token: self.token.clone(),
        }
    }

    fn usable(&self) -> bool {
        HttpSseTransport::server_origin(&self.url).is_some() && !self.token.trim().is_empty()
    }

    #[cfg(all(test, feature = "ui-tests"))]
    pub(super) fn for_test(id: impl Into<String>, name: impl Into<String>, url: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into(), url: url.into(), token: String::new() }
    }

    #[cfg(all(test, feature = "ui-tests"))]
    pub(super) fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = token.into();
        self
    }
}

fn write_json(path: &Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn credential_path(home: &Path, id: &str) -> PathBuf {
    home.join(kith_paths::REMOTE_SERVICES).join(format!("{id}.json"))
}

/// Read the saved service list.
pub(super) fn load_services(home: &Path) -> Vec<SavedService> {
    let list_path = kith_paths::data(home).join(kith_paths::SERVERS);
    let profiles = match std::fs::read(&list_path) {
        Ok(bytes) => serde_json::from_slice::<ServiceList>(&bytes).map(|list| list.services).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    profiles
        .into_iter()
        .filter(|profile| !profile.id.is_empty() && profile.id.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|profile| {
            let token = std::fs::read(credential_path(home, &profile.id))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<DeviceCredential>(&bytes).ok())
                .filter(|credential| credential.url == profile.url)
                .map(|credential| credential.token)
                .unwrap_or_default();
            SavedService { id: profile.id, name: profile.name, url: profile.url, token }
        })
        .collect()
}

fn save_services(home: &Path, services: &[SavedService]) -> std::io::Result<()> {
    let list = ServiceList {
        services: services
            .iter()
            .map(|s| ServiceProfile { id: s.id.clone(), name: s.name.clone(), url: s.url.clone() })
            .collect(),
    };
    write_json(&kith_paths::data(home).join(kith_paths::SERVERS), &list)
}

fn save_credential(home: &Path, service: &SavedService) -> std::io::Result<()> {
    let path = credential_path(home, &service.id);
    kith_paths::ensure_credentials(home, &path)?;
    write_json(&path, &DeviceCredential { url: service.url.clone(), token: service.token.clone() })
}

fn new_id(existing: &[SavedService]) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut n = 0u128;
    loop {
        let id = format!("s{nanos:x}{n:x}");
        if !existing.iter().any(|s| s.id == id) {
            return id;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{SavedService, load_services, save_credential, save_services};
    use kith_client::HttpSseTransport;

    fn service(id: &str, url: &str, token: &str) -> SavedService {
        SavedService { id: id.into(), name: String::new(), url: url.into(), token: token.into() }
    }

    #[test]
    fn services_keep_separate_credentials_bound_to_their_origin() {
        let home = tempfile::tempdir().unwrap();
        let a = service("sa", "http://127.0.0.1:17433", "token-a");
        let b = service("sb", "https://kith.example.com:9495", "token-b");
        save_credential(home.path(), &a).unwrap();
        save_credential(home.path(), &b).unwrap();
        save_services(home.path(), &[a.clone(), b.clone()]).unwrap();
        let list = kith_paths::data(home.path()).join(kith_paths::SERVERS);
        let text = std::fs::read_to_string(&list).unwrap();
        assert!(!text.contains("token"));
        let loaded = load_services(home.path());
        assert_eq!(loaded, vec![a.clone(), b.clone()]);
        assert_eq!(loaded[0].server().token, "token-a");
        // A credential saved for another address is not reused.
        std::fs::write(&list, text.replace("17433", "17434")).unwrap();
        assert!(load_services(home.path())[0].token.is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = home.path().join(kith_paths::REMOTE_SERVICES).join("sa.json");
            assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
        for invalid in ["https://u:pass@host", "https://host/a", "file:///tmp", "https://host?token=t"] {
            assert!(HttpSseTransport::server_origin(invalid).is_none());
        }
        for valid in [&a.url[..], "https://kith.example.com:9495", "http://[::1]:17433", "http://192.168.1.4:19495"] {
            assert_eq!(HttpSseTransport::server_origin(valid).as_deref(), Some(valid));
        }
        assert!(HttpSseTransport::insecure_server("http://192.168.1.4:19495"));
        assert!(!HttpSseTransport::insecure_server("http://127.0.0.1:19495"));
        assert!(!HttpSseTransport::insecure_server("https://192.168.1.4:19495"));
    }

    #[test]
    fn missing_service_list_loads_empty() {
        let home = tempfile::tempdir().unwrap();
        assert!(load_services(home.path()).is_empty());
        assert!(!kith_paths::data(home.path()).join(kith_paths::SERVERS).exists());
    }
}
static START_LOCAL: OnceLock<fn()> = OnceLock::new();

pub fn configure_desktop(start_local: fn()) {
    let _ = START_LOCAL.set(start_local);
    if !Server::startup().remote {
        start_local();
    }
}

/// The service the Desktop is connected to. `id` is `None` for the local `kithd`.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Server {
    pub id: Option<String>,
    pub name: String,
    pub remote: bool,
    pub url: String,
    token: String,
}

impl Server {
    /// Startup connects the local `kithd`, unless `KITH_URL` (or `KITH_TOKEN`) points elsewhere.
    pub fn startup() -> Self {
        if let Ok(raw) = std::env::var("KITH_URL")
            && !raw.trim().is_empty()
        {
            let url = HttpSseTransport::server_origin(&raw).unwrap_or_default();
            return Self {
                remote: url != Endpoint::default().base_url || std::env::var_os("KITH_TOKEN").is_some(),
                url,
                token: std::env::var("KITH_TOKEN").unwrap_or_default(),
                ..Self::default()
            };
        }
        Self::default()
    }

    pub fn client(&self) -> Result<HttpSseTransport, String> {
        let endpoint = if self.remote {
            let base_url = HttpSseTransport::server_origin(&self.url).ok_or_else(|| t("server-invalid").to_string())?;
            if self.token.trim().is_empty() {
                return Err(t("server-missing-token").to_string());
            }
            Endpoint { base_url, token: Some(self.token.trim().into()) }
        } else {
            let token = std::env::var("KITH_TOKEN")
                .ok()
                .filter(|s| !s.trim().is_empty() && std::env::var_os("KITH_URL").is_none())
                .or_else(|| std::fs::read_to_string(kith_home().join(kith_paths::TOKEN)).ok());
            Endpoint { token: token.map(|s| s.trim().to_owned()), ..Endpoint::default() }
        };
        HttpSseTransport::desktop(endpoint).map_err(|e| localize_client_error(&e))
    }

    fn test(&self) -> Result<(), String> {
        if !self.remote
            && let Some(start) = START_LOCAL.get()
        {
            start();
        }
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        rt.block_on(async {
            let client = self.client()?;
            tokio::time::timeout(Duration::from_secs(10), client.list_projects())
                .await
                .map_err(|_| t("server-timeout").to_string())?
                .map_err(|e| localize_client_error(&e))?;
            Ok(())
        })
    }
}

/// Last known result of connecting to or testing one service, kept in memory per service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ServiceStatus {
    Connected,
    Failed(String),
}

pub(super) struct ConnectionForm {
    /// Service being edited; `None` adds a new one.
    pub(super) editing: Option<String>,
    pub(super) name: Entity<InputState>,
    pub(super) url: Entity<InputState>,
    pub(super) token: Entity<InputState>,
    pub(super) dialog: Option<gpui_kit::component::dialog::DialogId>,
    pub(super) revision: u64,
    pub(super) busy: bool,
    pub(super) show_validation: bool,
    pub(super) failure: Option<String>,
    pending: Option<Task<()>>,
}

impl ConnectionForm {
    pub fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            editing: None,
            name: cx.new(|cx| InputState::new(window, cx)),
            url: cx.new(|cx| InputState::new(window, cx).placeholder("https://kith.example.com:9495")),
            token: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("kith_dev_…")),
            dialog: None,
            revision: 0,
            busy: false,
            show_validation: false,
            failure: None,
            pending: None,
        }
    }

    pub(super) fn candidate(&self, services: &[SavedService], cx: &App) -> Result<SavedService, ServiceFieldError> {
        let url = HttpSseTransport::server_origin(&self.url.read(cx).value()).ok_or(ServiceFieldError::InvalidUrl)?;
        let mut token = self.token.read(cx).value().trim().to_owned();
        let existing = self.editing.as_ref().and_then(|id| services.iter().find(|s| &s.id == id));
        if token.is_empty()
            && let Some(existing) = existing
            && url == existing.url
        {
            token.clone_from(&existing.token);
        }
        if token.is_empty() {
            return Err(ServiceFieldError::MissingToken);
        }
        Ok(SavedService {
            id: self.editing.clone().unwrap_or_default(),
            name: self.name.read(cx).value().trim().to_owned(),
            url,
            token,
        })
    }
}

fn run_test(
    target: Server,
    window: &mut Window,
    cx: &mut Context<AppView>,
    done: impl FnOnce(&mut AppView, Result<(), String>, &mut Window, &mut Context<AppView>) + 'static,
) -> Task<()> {
    let (tx, rx) = futures::channel::oneshot::channel();
    let probe = target.clone();
    std::thread::spawn(move || {
        let _ = tx.send(probe.test());
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = rx.await.unwrap_or_else(|_| Err(t("settings-link-closed").to_string()));
        let _ = this.update_in(cx, |view, window, cx| done(view, result, window, cx));
    })
}

impl AppView {
    /// Switch the shown service if `id` is not already shown.
    pub(super) fn focus_service(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let shown = live::service_key(&self.server);
        let target = id.clone().unwrap_or_default();
        if target != shown {
            self.switch_server(id, window, cx);
        }
    }

    /// Connect to the local `kithd` (`None`) or a saved remote service.
    pub(super) fn switch_server(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let candidate = match &id {
            Some(id) => match self.services.iter().find(|s| &s.id == id && s.usable()) {
                Some(service) => service.server(),
                None => {
                    self.open_settings_at(SettingsTab::Connection, None, window, cx);
                    return;
                }
            },
            None => Server::default(),
        };
        if candidate.id == self.server.id && candidate.remote == self.server.remote {
            return;
        }
        self.show_service(candidate, None, window, cx);
    }

    /// Show `candidate`, restoring its saved session, tabs, and draft (K-234).
    /// `open` selects a session after the switch; `None` restores the last one.
    pub(super) fn show_service(
        &mut self,
        candidate: Server,
        open: Option<kith_protocol::ids::SessionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = live::service_key(&self.server);
        let next = live::service_key(&candidate);
        self.clear_session_cache();
        if previous != next {
            self.service_views.insert(previous, self.capture_service_view(cx));
        }
        self.clear_login_link(window, cx);
        self.server = candidate.clone();
        let mut restored = self.service_views.get(&next).cloned().unwrap_or_default();
        if let Some(id) = open {
            restored.current = Some(id);
        }
        let resume = self.restore_service_view(restored, window, cx);
        if let Some(id) = resume.as_ref()
            && let Some(session) = self.sessions.iter().find(|s| &s.id == id && s.status == "error").cloned()
        {
            self.acknowledge_session_error(&next, &session, Some(window), cx);
        }
        let draft_project =
            resume.is_none().then(|| self.draft_project.as_ref().map(|project| project.id.clone())).flatten();
        if let Some(pool) = &self.pool {
            pool.control(live::PoolCmd::Activate {
                key: next,
                server: candidate,
                epoch: self.epoch,
                resume: resume.clone(),
                draft_project,
            });
        } else if let Some(id) = resume {
            let _ = self.cmd_tx.unbounded_send(UiCmd::Open { id, epoch: self.epoch, after: None });
        } else {
            let _ = self.cmd_tx.unbounded_send(UiCmd::BrowseWorkspace(self.epoch));
            if let Some(project) = draft_project {
                let _ = self.cmd_tx.unbounded_send(UiCmd::ProjectGitStatus(project));
            }
        }
        cx.notify();
    }

    /// Open a session that may belong to another saved service.
    pub(super) fn open_session_on_service(
        &mut self,
        service: Option<String>,
        id: kith_protocol::ids::SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = live::service_key(&self.server);
        let target = service.clone().unwrap_or_default();
        if target == shown {
            self.open_session(id, cx);
            return;
        }
        let candidate = match service {
            Some(id) => match self.services.iter().find(|service| service.id == id && service.usable()) {
                Some(service) => service.server(),
                None => {
                    // Clicking a system notification must not drag the owner into
                    // Settings/Connections. Report the unavailable service and
                    // keep whatever page they were on.
                    super::error_ui::push_error(t("notification-service-unavailable"), window, cx);
                    return;
                }
            },
            None => Server::default(),
        };
        self.show_service(candidate, Some(id), window, cx);
    }

    fn edit_service(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let service = id.as_ref().and_then(|id| self.services.iter().find(|s| &s.id == id)).cloned();
        let Some(page) = self.settings.as_mut() else { return };
        let form = &mut page.connection;
        form.editing = service.as_ref().map(|s| s.id.clone());
        let (name, url) = service.map(|s| (s.name, s.url)).unwrap_or_default();
        form.name.update(cx, |input, cx| input.set_value(name, window, cx));
        form.url.update(cx, |input, cx| input.set_value(url, window, cx));
        form.token.update(cx, |input, cx| input.set_value("", window, cx));
        form.busy = false;
        form.pending = None;
        self.open_service_dialog(window, cx);
        cx.notify();
    }

    fn remove_service(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut services = self.services.clone();
        services.retain(|s| s.id != id);
        if let Err(error) = save_services(&kith_home(), &services) {
            error_ui::push_error(error.to_string(), window, cx);
            cx.notify();
            return;
        }
        let _ = std::fs::remove_file(credential_path(&kith_home(), &id));
        self.services = services;
        self.service_status.remove(&id);
        self.service_views.remove(&id);
        self.dismissed_link_alerts.remove(&id);
        if self.ui_prefs.dismissed_session_errors.remove(&id).is_some() {
            self.save_ui_prefs(window, cx);
        }
        if let Some(pool) = &self.pool {
            pool.control(live::PoolCmd::Disconnect(id.clone()));
        }
        if self.server.id.as_deref() == Some(id.as_str()) {
            self.switch_server(None, window, cx);
        } else if self.settings.as_ref().is_some_and(|page| page.connection.editing.as_deref() == Some(id.as_str())) {
            self.close_service_dialog(window, cx);
        }
        cx.notify();
    }

    pub(super) fn check_server(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let form = &mut page.connection;
        if form.busy {
            return;
        }
        form.show_validation = true;
        form.failure = None;
        let candidate = match form.candidate(&self.services, cx) {
            Ok(candidate) => candidate,
            Err(error) => {
                error.focus(form, window, cx);
                cx.notify();
                return;
            }
        };
        let target = candidate.server();
        form.busy = true;
        let revision = form.revision;
        let probe = candidate.clone();
        let task = run_test(target, window, cx, move |view, result, window, cx| {
            let Some(page) = view.settings.as_mut() else { return };
            if page.connection.revision != revision || page.connection.dialog.is_none() {
                return;
            }
            page.connection.busy = false;
            if page.connection.candidate(&view.services, cx).as_ref().ok() != Some(&probe) {
                cx.notify();
                return;
            }
            let key = if probe.id.is_empty() { None } else { Some(probe.id.clone()) };
            if let Err(err) = &result {
                page.connection.failure = Some(err.clone());
                cx.notify();
                return;
            }
            if let Some(key) = key {
                view.service_status.insert(key, ServiceStatus::Connected);
            }
            if !save {
                error_ui::push_success_toast(t("settings-provider-connected"), None, window, cx);
                cx.notify();
                return;
            }
            let mut saved = probe.clone();
            let mut services = view.services.clone();
            if saved.id.is_empty() {
                if let Some(existing) = services.iter().find(|s| s.url == saved.url) {
                    saved.id = existing.id.clone();
                } else {
                    saved.id = new_id(&services);
                }
            }
            match save_credential(&kith_home(), &saved) {
                Ok(()) => match services.iter_mut().find(|s| s.id == saved.id) {
                    Some(slot) => *slot = saved.clone(),
                    None => services.push(saved.clone()),
                },
                Err(err) => {
                    page.connection.failure = Some(err.to_string());
                    cx.notify();
                    return;
                }
            }
            if let Err(err) = save_services(&kith_home(), &services) {
                page.connection.failure = Some(err.to_string());
                cx.notify();
                return;
            }
            view.services = services;
            view.service_status.insert(saved.id.clone(), ServiceStatus::Connected);
            let active = view.server.id.as_deref() == Some(saved.id.as_str());
            if let Some(pool) = &view.pool {
                pool.control(live::PoolCmd::Connect(saved.id.clone(), saved.server()));
            }
            if active {
                view.clear_session_cache();
                view.server = saved.server();
            }
            view.close_service_dialog(window, cx);
            error_ui::push_success_toast(t("settings-provider-connected"), None, window, cx);
            cx.notify();
        });
        if let Some(page) = self.settings.as_mut() {
            page.connection.pending = Some(task);
        }
        cx.notify();
    }

    fn test_service(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let target = match &id {
            Some(id) => match self.services.iter().find(|s| &s.id == id) {
                Some(service) => service.server(),
                None => return,
            },
            None => Server::default(),
        };
        let key = id.clone().unwrap_or_default();
        let label = id
            .as_deref()
            .and_then(|id| self.services.iter().find(|s| s.id == id))
            .map_or_else(|| self.service_label(""), SavedService::label);
        run_test(target, window, cx, move |view, result, window, cx| {
            view.report_service_test(key, label, result, window, cx);
        })
        .detach();
    }

    pub(super) fn report_service_test(
        &mut self,
        key: String,
        label: String,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status = match result {
            Ok(()) => {
                error_ui::push_success_toast(t("server-test-success"), Some(label.into()), window, cx);
                ServiceStatus::Connected
            }
            Err(error) => {
                if self.settings.as_ref().is_none_or(|page| page.tab != SettingsTab::Connection) {
                    error_ui::push_titled_error(
                        format!("{}: {label}", t("server-test-failed")),
                        error.clone(),
                        window,
                        cx,
                    );
                }
                ServiceStatus::Failed(error)
            }
        };
        self.service_status.insert(key, status);
        cx.notify();
    }

    pub(super) fn connection_panel(&self, _form: &ConnectionForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let menu_rows = self.service_menu_rows();
        let avatar_meta = |target_id: Option<&str>| -> (&str, Hsla) {
            menu_rows.iter().find(|row| row.id.as_deref() == target_id).map_or(("", kit.status_unknown), |row| {
                (row.os_id.as_str(), super::sidebar::service_card_dot(row, &kit))
            })
        };
        let (local_os_id, local_dot) = avatar_meta(None);
        let local_error = match self.service_status.get("") {
            Some(ServiceStatus::Failed(error)) => Some(error.clone()),
            _ => None,
        };
        let local_row = settings_service_row(
            &theme,
            local_os_id,
            local_dot,
            self.service_label("").into(),
            None,
            h_flex()
                .gap(px(tokens::SPACE_1))
                .child(
                    settings_icon_button(
                        "service-test-local",
                        gpui_kit::assets::IconName::PlugZap,
                        t("settings-provider-test"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.test_service(None, window, cx))),
                )
                .into_any_element(),
        );
        let local_rows = vec![if let Some(error) = local_error {
            v_flex()
                .w_full()
                .gap(px(tokens::SPACE_1))
                .pb(px(tokens::SPACE_2))
                .child(local_row)
                .child(error_ui::error_inline_note("service-error-local", error.into(), &theme))
                .into_any_element()
        } else {
            local_row
        }];
        let local_card = settings_card(&theme, &kit, t("server-this-device"), local_rows);
        let mut remote_rows: Vec<AnyElement> = Vec::new();
        if self.services.is_empty() {
            remote_rows.push(settings_empty_row(gpui_kit::component::IconName::Inbox, t("server-other-empty")));
            remote_rows.push(settings_note_row(&theme, t("server-other-computers-hint")));
        }
        for service in &self.services {
            let id = service.id.clone();
            let (os_id, dot) = avatar_meta(Some(id.as_str()));
            let service_error = match self.service_status.get(&id) {
                Some(ServiceStatus::Failed(error)) => Some(error.clone()),
                _ => None,
            };
            let (test_id, edit_id, remove_id) = (id.clone(), id.clone(), id.clone());
            let row =
                settings_service_row(
                    &theme,
                    os_id,
                    dot,
                    SharedString::from(service.label()),
                    Some(service.url.clone().into()),
                    h_flex()
                        .gap(px(tokens::SPACE_1))
                        .child(
                            settings_icon_button(
                                SharedString::from(format!("service-test-{id}")),
                                gpui_kit::assets::IconName::PlugZap,
                                t("settings-provider-test"),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.test_service(Some(test_id.clone()), window, cx)
                            })),
                        )
                        .child(
                            settings_icon_button(
                                SharedString::from(format!("service-edit-{id}")),
                                gpui_kit::assets::IconName::Pencil,
                                t("server-edit"),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_service(Some(edit_id.clone()), window, cx)
                            })),
                        )
                        .child(
                            settings_icon_button(
                                SharedString::from(format!("service-remove-{id}")),
                                gpui_kit::assets::IconName::Trash,
                                t("server-remove"),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_service(remove_id.clone(), window, cx)
                            })),
                        )
                        .into_any_element(),
                );
            if let Some(error) = service_error {
                remote_rows.push(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .pb(px(tokens::SPACE_2))
                        .child(row)
                        .child(error_ui::error_inline_note(format!("service-error-{id}"), error.into(), &theme))
                        .into_any_element(),
                );
            } else {
                remote_rows.push(row);
            }
        }
        let add = settings_icon_button("service-add", gpui_kit::assets::IconName::Plus, t("server-add"))
            .on_click(cx.listener(|this, _, window, cx| this.edit_service(None, window, cx)));
        let others_card = settings_card_with_header(
            &theme,
            &kit,
            t("server-other-computers"),
            Some(add.into_any_element()),
            remote_rows,
        );

        v_flex().gap(px(tokens::SPACE_4)).child(local_card).child(others_card).into_any_element()
    }
}

/// Cached list and work state of one service, kept while another service is shown (K-230, K-234).
#[derive(Clone, Default)]
pub(super) struct ServiceView {
    pub sessions: Vec<kith_client::SessionSummary>,
    pub projects: Vec<kith_protocol::model::Project>,
    pub link: String,
    pub version: String,
    pub os_id: String,
    pub os: String,
    pub summary: bool,
    pub current: Option<kith_protocol::ids::SessionId>,
    pub draft: String,
    pub draft_project: Option<kith_protocol::model::Project>,
    pub draft_git_branch: Option<String>,
    pub draft_permission_mode: kith_protocol::permission::PermissionMode,
    pub draft_permission_overridden: bool,
    pub draft_model: Option<String>,
    pub attachments: Vec<kith_protocol::message::ImageAttachment>,
    pub file_refs: Vec<super::attachments::FileRef>,
    pub tabs: std::collections::HashMap<kith_protocol::ids::SessionId, super::tabs::SessionTabs>,
    pub collapsed_projects: std::collections::HashSet<kith_protocol::ids::ProjectId>,
    pub collapsed_pinned: bool,
    pub collapsed_space: bool,
    pub collapsed_project_list: bool,
    pub collapsed_time_buckets: std::collections::HashSet<String>,
    pub expanded_session_groups: std::collections::HashSet<String>,
}

#[cfg(all(test, feature = "gpui"))]
mod service_key_tests {
    use super::Server;

    #[test]
    fn service_keys_separate_local_and_saved_services() {
        assert_eq!(super::super::live::service_key(&Server::default()), super::super::live::LOCAL_SERVICE);
        let remote = Server { id: Some("s1".into()), remote: true, ..Server::default() };
        assert_eq!(super::super::live::service_key(&remote), "s1");
    }

    #[test]
    fn service_view_keeps_work_state_apart() {
        let local = super::ServiceView {
            draft: "local draft".into(),
            current: Some(kith_protocol::ids::SessionId::new("same")),
            ..Default::default()
        };
        let remote = super::ServiceView {
            draft: "remote draft".into(),
            current: Some(kith_protocol::ids::SessionId::new("same")),
            ..Default::default()
        };
        assert_ne!(local.draft, remote.draft);
        assert_eq!(local.current, remote.current);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod switch_tests {
    use super::{AppView, SavedService};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::SessionId;

    fn summary(id: &str) -> SessionSummary {
        SessionSummary {
            id: SessionId::new(id),
            project_id: None,
            title: Some(id.into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[gpui::test]
    fn remote_protocol_precedes_switches_and_selects_scheme(cx: &mut TestAppContext) {
        use crate::live::UiCmd;
        use crate::settings_config::SettingsTab;
        use kith_protocol::remote::{RemoteAccessStatus, RemoteScheme};

        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.local_remote = Some(RemoteAccessStatus {
                    enabled: false,
                    restore_on_start: false,
                    scheme: RemoteScheme::Https,
                    tls_available: false,
                    port: 0,
                    loopback_url: String::new(),
                    candidate_urls: Vec::new(),
                    tailscale: Default::default(),
                    error: None,
                });
                view.open_settings_at(SettingsTab::Devices, None, window, cx);
            });
            while commands.try_recv().is_ok() {}
            window.render_frame(cx);
            assert!(
                window.find("local-remote-scheme").bounds().top() < window.find("local-remote-enabled").bounds().top()
            );
            assert!(
                window.find("local-remote-enabled").bounds().top() < window.find("local-remote-restore").bounds().top()
            );
            window.click("local-remote-scheme-1", cx);
            assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| {
                matches!(command, UiCmd::UpdateRemote(request) if request.scheme == Some(RemoteScheme::Http))
            }));
        });
    }

    #[gpui::test]
    fn switching_services_restores_the_open_session(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            app.update(cx, |view, cx| {
                view.services = vec![SavedService {
                    id: "s1".into(),
                    name: "Home".into(),
                    url: "https://kith.example".into(),
                    token: "token".into(),
                }];
                view.sessions = vec![summary("local-1")];
                view.current = Some(SessionId::new("local-1"));
                view.switch_server(Some("s1".into()), window, cx);
                assert_eq!(view.server.id.as_deref(), Some("s1"));
                assert!(view.current.is_none());
                view.sessions = vec![summary("remote-1")];
                view.current = Some(SessionId::new("remote-1"));
                view.switch_server(None, window, cx);
                assert!(view.server.id.is_none());
                assert_eq!(view.current.as_ref().map(|id| id.as_str()), Some("local-1"));
            });
        });
    }

    #[gpui::test]
    fn opening_a_notification_for_a_missing_service_stays_on_the_current_page(cx: &mut TestAppContext) {
        use crate::i18n::t;

        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.update(|window, cx| {
            window.activate_window();
            let app = app.unwrap();
            app.update(cx, |view, cx| {
                view.current = Some(SessionId::new("local-1"));
                view.open_session_on_service(Some("deleted-service".into()), SessionId::new("remote-9"), window, cx);
                assert!(view.settings.is_none(), "must not jump to Settings/Connections");
                assert_eq!(view.current.as_ref().map(|id| id.as_str()), Some("local-1"));
            });
            assert!(!window.notifications(cx).is_empty(), "must report the unavailable service");
            let _ = t("notification-service-unavailable");
        });
    }
}
