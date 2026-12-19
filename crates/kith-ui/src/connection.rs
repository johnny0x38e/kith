use super::app::AppView;
use super::i18n::{localize_client_error, t};
use super::live::{self, UiCmd, kith_home};
use super::settings::{action_button, settings_card, settings_detail_row, settings_row, settings_switch};
use super::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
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

/// Single-server profile written by earlier Desktop versions (`state/desktop/server.json`).
#[derive(serde::Deserialize)]
struct LegacyProfile {
    url: String,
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

/// Read the saved service list, moving a single remote profile from earlier versions into it once.
pub(super) fn load_services(home: &Path) -> Vec<SavedService> {
    let list_path = kith_paths::data(home).join(kith_paths::SERVERS);
    let profiles = match std::fs::read(&list_path) {
        Ok(bytes) => serde_json::from_slice::<ServiceList>(&bytes).map(|list| list.services).unwrap_or_default(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => import_legacy(home).unwrap_or_default(),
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
        let id = format!("s{:x}{:x}", nanos, n);
        if !existing.iter().any(|s| s.id == id) {
            return id;
        }
        n += 1;
    }
}

/// Import the earlier single remote profile and its token. The old files stay untouched.
fn import_legacy(home: &Path) -> std::io::Result<Vec<ServiceProfile>> {
    let legacy: Option<LegacyProfile> = std::fs::read(kith_paths::data(home).join(kith_paths::SERVER))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let mut profiles = Vec::new();
    if let Some(legacy) = legacy
        && let Some(url) = HttpSseTransport::server_origin(&legacy.url)
    {
        let token = std::fs::read(home.join(kith_paths::REMOTE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<DeviceCredential>(&bytes).ok())
            .filter(|credential| credential.url == legacy.url)
            .map(|credential| credential.token)
            .unwrap_or_default();
        if !url.is_empty() && !token.trim().is_empty() {
            let service = SavedService { id: "legacy".into(), name: String::new(), url, token };
            save_credential(home, &service)?;
            profiles.push(ServiceProfile { id: service.id, name: service.name, url: service.url });
        }
    }
    save_services(
        home,
        &profiles
            .iter()
            .map(|p| SavedService { id: p.id.clone(), name: p.name.clone(), url: p.url.clone(), token: String::new() })
            .collect::<Vec<_>>(),
    )?;
    Ok(profiles)
}

#[cfg(test)]
mod tests {
    use super::{SavedService, Server, load_services, save_credential, save_services};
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
    fn legacy_single_remote_profile_is_imported_once_and_startup_stays_local() {
        let home = tempfile::tempdir().unwrap();
        let state = kith_paths::data(home.path()).join(kith_paths::SERVER);
        std::fs::create_dir_all(state.parent().unwrap()).unwrap();
        std::fs::write(&state, r#"{"remote":true,"url":"http://127.0.0.1:17433"}"#).unwrap();
        let credential = home.path().join(kith_paths::REMOTE);
        std::fs::create_dir_all(credential.parent().unwrap()).unwrap();
        std::fs::write(&credential, r#"{"url":"http://127.0.0.1:17433","token":"device"}"#).unwrap();
        let loaded = load_services(home.path());
        assert_eq!(loaded, vec![service("legacy", "http://127.0.0.1:17433", "device")]);
        assert_eq!(load_services(home.path()), loaded);
        assert!(!Server::default().remote);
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
    editing: Option<String>,
    name: Entity<InputState>,
    url: Entity<InputState>,
    token: Entity<InputState>,
    message: String,
    pending: Option<Task<()>>,
}

impl ConnectionForm {
    pub fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            editing: None,
            name: cx.new(|cx| InputState::new(window, cx)),
            url: cx.new(|cx| InputState::new(window, cx).placeholder("https://kith.example.com:9495")),
            token: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("kith_dev_…")),
            message: String::new(),
            pending: None,
        }
    }

    fn candidate(&self, services: &[SavedService], cx: &App) -> SavedService {
        let url = HttpSseTransport::server_origin(&self.url.read(cx).value()).unwrap_or_default();
        let mut token = self.token.read(cx).value().trim().to_owned();
        let existing = self.editing.as_ref().and_then(|id| services.iter().find(|s| &s.id == id));
        if token.is_empty()
            && let Some(existing) = existing
            && url == existing.url
        {
            token.clone_from(&existing.token);
        }
        SavedService {
            id: self.editing.clone().unwrap_or_default(),
            name: self.name.read(cx).value().trim().to_owned(),
            url,
            token,
        }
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
        if previous != next {
            self.service_views.insert(previous, self.capture_service_view(cx));
        }
        self.server = candidate.clone();
        let mut restored = self.service_views.get(&next).cloned().unwrap_or_default();
        if let Some(id) = open {
            restored.current = Some(id);
        }
        let resume = self.restore_service_view(restored, window, cx);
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
            let _ = self.cmd_tx.unbounded_send(UiCmd::Open { id, epoch: self.epoch });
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
                    self.open_settings_at(SettingsTab::Connection, None, window, cx);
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
        form.message.clear();
        form.pending = None;
        cx.notify();
    }

    fn remove_service(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut services = self.services.clone();
        services.retain(|s| s.id != id);
        if let Err(error) = save_services(&kith_home(), &services) {
            if let Some(page) = self.settings.as_mut() {
                page.connection.message = error.to_string();
            }
            cx.notify();
            return;
        }
        let _ = std::fs::remove_file(credential_path(&kith_home(), &id));
        self.services = services;
        self.service_status.remove(&id);
        self.service_views.remove(&id);
        if let Some(pool) = &self.pool {
            pool.control(live::PoolCmd::Disconnect(id.clone()));
        }
        if self.server.id.as_deref() == Some(id.as_str()) {
            self.switch_server(None, window, cx);
        } else if self.settings.as_ref().is_some_and(|page| page.connection.editing.as_deref() == Some(id.as_str())) {
            self.edit_service(None, window, cx);
        }
        cx.notify();
    }

    fn check_server(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let form = &mut page.connection;
        let candidate = form.candidate(&self.services, cx);
        if candidate.url.is_empty() {
            form.message = t("server-invalid").to_string();
            cx.notify();
            return;
        }
        if candidate.token.trim().is_empty() {
            form.message = t("server-missing-token").to_string();
            cx.notify();
            return;
        }
        let target = candidate.server();
        form.message = t("link-connecting").to_string();
        let probe = candidate.clone();
        let task = run_test(target, window, cx, move |view, result, window, cx| {
            let Some(page) = view.settings.as_mut() else { return };
            if page.connection.candidate(&view.services, cx) != probe {
                page.connection.message.clear();
                cx.notify();
                return;
            }
            let key = if probe.id.is_empty() { None } else { Some(probe.id.clone()) };
            if let Err(err) = &result {
                if let Some(key) = key {
                    view.service_status.insert(key, ServiceStatus::Failed(err.clone()));
                }
                if let Some(page) = view.settings.as_mut() {
                    page.connection.message = err.clone();
                }
                cx.notify();
                return;
            }
            if let Some(key) = key {
                view.service_status.insert(key, ServiceStatus::Connected);
            }
            if !save {
                if let Some(page) = view.settings.as_mut() {
                    page.connection.message = t("settings-provider-connected").to_string();
                }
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
                    if let Some(page) = view.settings.as_mut() {
                        page.connection.message = err.to_string();
                    }
                    cx.notify();
                    return;
                }
            }
            if let Err(err) = save_services(&kith_home(), &services) {
                if let Some(page) = view.settings.as_mut() {
                    page.connection.message = err.to_string();
                }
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
                view.server = saved.server();
            }
            view.edit_service(None, window, cx);
            if let Some(page) = view.settings.as_mut() {
                page.connection.message = t("settings-provider-connected").to_string();
            }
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
        run_test(target, window, cx, move |view, result, _, cx| {
            let status = match result {
                Ok(()) => ServiceStatus::Connected,
                Err(error) => ServiceStatus::Failed(error),
            };
            view.service_status.insert(key, status);
            cx.notify();
        })
        .detach();
    }

    pub(super) fn connection_panel(&self, form: &ConnectionForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let local_card = settings_card(
            &theme,
            &kit,
            t("server-this-device"),
            vec![settings_detail_row(
                &theme,
                self.service_label(""),
                match self.service_status.get("") {
                    Some(ServiceStatus::Failed(error)) => Some(error.clone().into()),
                    _ => None,
                },
                h_flex()
                    .gap(px(tokens::SPACE_2))
                    .child(
                        action_button(Button::new("service-test-local"))
                            .label(t("settings-provider-test"))
                            .on_click(cx.listener(|this, _, window, cx| this.test_service(None, window, cx))),
                    )
                    .into_any_element(),
            )],
        );
        let mut remote_rows: Vec<AnyElement> = Vec::new();
        if self.services.is_empty() {
            remote_rows.push(settings_row(
                &theme,
                t("server-other-empty"),
                Some(t("server-other-computers-hint")),
                div().into_any_element(),
            ));
        }
        for service in &self.services {
            let id = service.id.clone();
            let description = match self.service_status.get(&id) {
                Some(ServiceStatus::Failed(error)) => format!("{} · {error}", service.url),
                _ => service.url.clone(),
            };
            let (test_id, edit_id, remove_id) = (id.clone(), id.clone(), id.clone());
            remote_rows.push(settings_detail_row(
                &theme,
                SharedString::from(service.label()),
                Some(description.into()),
                h_flex()
                    .gap(px(tokens::SPACE_2))
                    .child(
                        action_button(Button::new(SharedString::from(format!("service-test-{id}"))))
                            .label(t("settings-provider-test"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.test_service(Some(test_id.clone()), window, cx)
                            })),
                    )
                    .child(
                        action_button(Button::new(SharedString::from(format!("service-edit-{id}"))))
                            .label(t("server-edit"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_service(Some(edit_id.clone()), window, cx)
                            })),
                    )
                    .child(
                        action_button(Button::new(SharedString::from(format!("service-remove-{id}"))))
                            .label(t("server-remove"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_service(remove_id.clone(), window, cx)
                            })),
                    )
                    .into_any_element(),
            ));
        }
        let others_card = settings_card(&theme, &kit, t("server-other-computers"), remote_rows);

        let mut form_rows = vec![
            settings_row(
                &theme,
                t("server-name"),
                None,
                Input::new(&form.name).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
            settings_row(
                &theme,
                t("server-url"),
                None,
                Input::new(&form.url).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
            settings_row(
                &theme,
                div()
                    .id("server-token-label")
                    .tooltip(|window, cx| crate::tooltip::caption_tooltip(t("server-hint"), window, cx))
                    .child(t("server-token")),
                None,
                Input::new(&form.token).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ),
        ];
        if HttpSseTransport::insecure_server(&form.url.read(cx).value()) {
            form_rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.danger)
                    .child(t("server-insecure"))
                    .into_any_element(),
            );
        }
        if std::env::var_os("KITH_URL").is_some() {
            form_rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.muted_foreground)
                    .child(t("server-env"))
                    .into_any_element(),
            );
        }
        let editing = form.editing.is_some();
        form_rows.push(
            h_flex()
                .w_full()
                .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                .items_center()
                .justify_end()
                .gap(px(tokens::SPACE_2))
                .py(px(tokens::SETTINGS_ROW_PAD_Y))
                .when(editing, |row| {
                    row.child(
                        action_button(Button::new("cancel-server"))
                            .label(t("server-cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.edit_service(None, window, cx))),
                    )
                })
                .child(
                    action_button(Button::new("test-server"))
                        .label(t("settings-provider-test"))
                        .on_click(cx.listener(|this, _, window, cx| this.check_server(false, window, cx))),
                )
                .child(
                    action_button(Button::new("save-server"))
                        .primary()
                        .label(t("server-save"))
                        .on_click(cx.listener(|this, _, window, cx| this.check_server(true, window, cx))),
                )
                .into_any_element(),
        );
        if !form.message.is_empty() {
            form_rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.muted_foreground)
                    .child(form.message.clone())
                    .into_any_element(),
            );
        }
        let title = if editing { t("server-edit-service") } else { t("server-add") };
        v_flex()
            .gap(px(tokens::SPACE_4))
            .child(local_card)
            .child(others_card)
            .child(settings_card(&theme, &kit, title, form_rows))
            .into_any_element()
    }

    pub(super) fn local_remote_rows(
        &self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let Some(status) = &self.local_remote else {
            rows.push(settings_detail_row(
                theme,
                t("server-remote-access"),
                Some(self.local_remote_error.clone().unwrap_or_else(|| t("server-remote-loading").to_string()).into()),
                div().into_any_element(),
            ));
            return rows;
        };
        let enabled = status.enabled;
        let scheme = status.scheme;
        let tls_available = status.tls_available;
        let remote_access = settings_switch("local-remote-enabled", enabled, cx, move |this, value, _, cx| {
            if value && scheme == kith_protocol::remote::RemoteScheme::Https && !tls_available {
                this.local_remote_error = Some(t("server-remote-tls-missing").to_string());
                cx.notify();
                return;
            }
            this.local_remote_error = None;
            if !value && let Some(status) = &mut this.local_remote {
                status.enabled = false;
                status.candidate_urls.clear();
            }
            let _ = this.cmd_tx.unbounded_send(UiCmd::UpdateRemote(kith_protocol::remote::UpdateRemoteAccessRequest {
                enabled: Some(value),
                scheme: Some(scheme),
                ..Default::default()
            }));
            cx.notify();
        });
        if let Some(error) = &self.local_remote_error {
            rows.push(settings_detail_row(theme, t("server-remote-access"), Some(error.clone().into()), remote_access));
        } else {
            rows.push(settings_row(
                theme,
                t("server-remote-access"),
                Some(t("server-allow-others-hint")),
                remote_access,
            ));
        }
        rows.push(settings_row(
            theme,
            t("server-remote-restore"),
            Some(t("server-remote-restore-hint")),
            settings_switch("local-remote-restore", status.restore_on_start, cx, |this, value, _, cx| {
                if let Some(status) = &mut this.local_remote {
                    status.restore_on_start = value;
                }
                let _ =
                    this.cmd_tx.unbounded_send(UiCmd::UpdateRemote(kith_protocol::remote::UpdateRemoteAccessRequest {
                        restore_on_start: Some(value),
                        ..Default::default()
                    }));
                cx.notify();
            }),
        ));
        let scheme_control = h_flex()
            .gap(px(tokens::SPACE_2))
            .child(
                action_button(Button::new("local-remote-https"))
                    .label("HTTPS")
                    .disabled(scheme == kith_protocol::remote::RemoteScheme::Https)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.local_remote_error = None;
                        let _ = this.cmd_tx.unbounded_send(UiCmd::UpdateRemote(
                            kith_protocol::remote::UpdateRemoteAccessRequest {
                                scheme: Some(kith_protocol::remote::RemoteScheme::Https),
                                ..Default::default()
                            },
                        ));
                        cx.notify();
                    })),
            )
            .child(
                action_button(Button::new("local-remote-http"))
                    .label("HTTP")
                    .disabled(scheme == kith_protocol::remote::RemoteScheme::Http)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.local_remote_error = None;
                        let _ = this.cmd_tx.unbounded_send(UiCmd::UpdateRemote(
                            kith_protocol::remote::UpdateRemoteAccessRequest {
                                scheme: Some(kith_protocol::remote::RemoteScheme::Http),
                                ..Default::default()
                            },
                        ));
                        cx.notify();
                    })),
            )
            .into_any_element();
        if scheme == kith_protocol::remote::RemoteScheme::Http {
            rows.push(settings_detail_row(
                theme,
                t("server-remote-scheme"),
                Some(t("server-insecure")),
                scheme_control,
            ));
        } else if !tls_available {
            rows.push(settings_detail_row(
                theme,
                t("server-remote-scheme"),
                Some(t("server-remote-tls-missing")),
                scheme_control,
            ));
        } else {
            rows.push(settings_row(
                theme,
                t("server-remote-scheme"),
                Some(t("server-remote-scheme-hint")),
                scheme_control,
            ));
        }
        if enabled {
            let addresses = if status.candidate_urls.is_empty() {
                div().text_color(theme.muted_foreground).child(t("server-remote-no-address")).into_any_element()
            } else {
                let copy = t("server-remote-copy-address");
                let mut list = v_flex().gap(px(tokens::SPACE_1)).items_end();
                for (index, url) in status.candidate_urls.iter().enumerate() {
                    list = list.child(
                        h_flex()
                            .gap(px(tokens::SPACE_2))
                            .items_center()
                            .child(div().text_color(theme.muted_foreground).child(url.clone()))
                            .child(
                                Clipboard::new(SharedString::from(format!("copy-remote-address-{index}")))
                                    .small()
                                    .tooltip(copy.clone())
                                    .accessibility_label(copy.clone())
                                    .value(url.clone()),
                            ),
                    );
                }
                list.into_any_element()
            };
            rows.push(settings_row(
                theme,
                t("server-remote-addresses"),
                Some(t("server-remote-addresses-hint")),
                addresses,
            ));
        }
        if let Some(error) = &status.error {
            rows.push(settings_detail_row(
                theme,
                t("server-remote-error"),
                Some(error.clone().into()),
                div().into_any_element(),
            ));
        }
        rows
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
    pub tabs: std::collections::HashMap<kith_protocol::ids::SessionId, super::tabs::SessionTabs>,
    pub collapsed_projects: std::collections::HashSet<kith_protocol::ids::ProjectId>,
    pub collapsed_space: bool,
    pub collapsed_project_list: bool,
    pub inactive_current: Option<kith_protocol::ids::SessionId>,
    pub inactive_draft: String,
    pub inactive_draft_project: Option<kith_protocol::model::Project>,
    pub inactive_draft_git_branch: Option<String>,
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
        let mut local = super::ServiceView::default();
        local.draft = "local draft".into();
        local.current = Some(kith_protocol::ids::SessionId::new("same"));
        let mut remote = super::ServiceView::default();
        remote.draft = "remote draft".into();
        remote.current = Some(kith_protocol::ids::SessionId::new("same"));
        assert_ne!(local.draft, remote.draft);
        assert_eq!(local.current, remote.current);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod switch_tests {
    use super::{AppView, SavedService};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::{AppContext as _, TestAppContext};
    use kith_client::SessionSummary;
    use kith_protocol::ids::SessionId;

    fn summary(id: &str) -> SessionSummary {
        SessionSummary {
            id: SessionId::new(id),
            project_id: None,
            title: Some(id.into()),
            archived_at: None,
            cwd: None,
            model: None,
            permission_mode: Default::default(),
            work_mode: Default::default(),
            status: "idle".into(),
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        }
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
}
