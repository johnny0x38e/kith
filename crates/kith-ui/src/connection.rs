use super::app::AppView;
use super::i18n::{localize_client_error, t};
use super::live::{self, kith_home};
use super::settings::{action_button, choice, settings_card, settings_row, settings_segmented_control};
use super::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;
use kith_client::{Endpoint, HttpSseTransport};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(serde::Serialize, serde::Deserialize)]
struct Profile {
    remote: bool,
    url: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DeviceCredential {
    url: String,
    token: String,
}

fn write_json(path: &std::path::Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{HttpSseTransport, Server};

    #[test]
    fn server_profile_is_private_and_bound_to_one_origin() {
        let home = tempfile::tempdir().unwrap();
        let remote = Server { remote: true, url: "http://127.0.0.1:17433".into(), token: "device".into() };
        remote.save(home.path()).unwrap();
        let state = kith_paths::data(home.path()).join(kith_paths::SERVER);
        let text = std::fs::read_to_string(&state).unwrap();
        assert!(!text.contains("device") && !text.contains("token"));
        assert!(remote == Server::read_profile(home.path()));
        let local = Server { remote: false, ..remote.clone() };
        local.save(home.path()).unwrap();
        assert!(Server::read_profile(home.path()).remote_profile() == Some(remote));
        std::fs::write(&state, text.replace("17433", "17434")).unwrap();
        assert!(Server::read_profile(home.path()).token.is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(home.path().join(kith_paths::REMOTE)).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        for invalid in ["https://u:pass@host", "https://host/a", "file:///tmp", "https://host?token=t"] {
            assert!(HttpSseTransport::server_origin(invalid).is_none());
        }
        for valid in
            [&remote.url[..], "https://kith.example.com:9495", "http://[::1]:17433", "http://192.168.1.4:19495"]
        {
            assert_eq!(HttpSseTransport::server_origin(valid).as_deref(), Some(valid));
        }
        assert!(HttpSseTransport::insecure_server("http://192.168.1.4:19495"));
        assert!(!HttpSseTransport::insecure_server("http://127.0.0.1:19495"));
        assert!(!HttpSseTransport::insecure_server("https://192.168.1.4:19495"));
    }
}
static START_LOCAL: OnceLock<fn()> = OnceLock::new();

pub fn configure_desktop(start_local: fn()) {
    let _ = START_LOCAL.set(start_local);
    if !Server::startup().remote {
        start_local();
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Server {
    pub remote: bool,
    pub url: String,
    token: String,
}

impl Server {
    pub fn startup() -> Self {
        Self::load()
    }

    fn load() -> Self {
        if let Ok(raw) = std::env::var("KITH_URL")
            && !raw.trim().is_empty()
        {
            let url = HttpSseTransport::server_origin(&raw).unwrap_or_default();
            return Self {
                remote: url != Endpoint::default().base_url || std::env::var_os("KITH_TOKEN").is_some(),
                url,
                token: std::env::var("KITH_TOKEN").unwrap_or_default(),
            };
        }
        Self::read_profile(&kith_home())
    }

    fn read_profile(home: &std::path::Path) -> Self {
        let state = kith_paths::data(home).join(kith_paths::SERVER);
        let profile: Profile = match std::fs::read(state) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            data => match data.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) {
                Some(profile) => profile,
                None => return Self { remote: true, ..Self::default() },
            },
        };
        let token = std::fs::read(home.join(kith_paths::REMOTE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<DeviceCredential>(&bytes).ok())
            .filter(|credential| credential.url == profile.url)
            .map(|credential| credential.token)
            .unwrap_or_default();
        Self { remote: profile.remote, url: profile.url, token }
    }

    fn save(&self, home: &std::path::Path) -> std::io::Result<()> {
        if self.remote {
            let path = home.join(kith_paths::REMOTE);
            kith_paths::ensure_credentials(home, &path)?;
            write_json(&path, &DeviceCredential { url: self.url.clone(), token: self.token.clone() })?;
        }
        let state = kith_paths::data(home).join(kith_paths::SERVER);
        write_json(&state, &Profile { remote: self.remote, url: self.url.clone() })
    }

    /// The saved remote server, when the profile has both an address and a token.
    pub(super) fn remote_profile(&self) -> Option<Server> {
        let url = HttpSseTransport::server_origin(&self.url)?;
        let token = self.token.trim();
        (!url.is_empty() && !token.is_empty()).then(|| Server { remote: true, url, token: token.to_owned() })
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

pub(super) struct ConnectionForm {
    remote: bool,
    url: Entity<InputState>,
    token: Entity<InputState>,
    message: String,
    pending: Option<Task<()>>,
}

impl ConnectionForm {
    pub fn new(server: &Server, window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            remote: server.remote,
            url: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("https://kith.example.com:9495")
                    .default_value(server.url.clone())
            }),
            token: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("kith_dev_…")),
            message: String::new(),
            pending: None,
        }
    }

    fn candidate(&self, active: &Server, cx: &App) -> Server {
        if !self.remote {
            return Server { remote: false, ..active.clone() };
        }
        let url = HttpSseTransport::server_origin(&self.url.read(cx).value()).unwrap_or_default();
        let mut token = self.token.read(cx).value().trim().to_owned();
        if token.is_empty() && url == active.url {
            token.clone_from(&active.token);
        }
        Server { remote: true, url, token }
    }
}

impl AppView {
    /// Switch between the local daemon and the saved remote server from the sidebar status menu.
    pub(super) fn switch_server(&mut self, remote: bool, window: &mut Window, cx: &mut Context<Self>) {
        let candidate = if remote {
            match self.server.remote_profile() {
                Some(server) => server,
                None => {
                    self.open_settings_at(SettingsTab::Connection, None, window, cx);
                    return;
                }
            }
        } else {
            Server { remote: false, ..self.server.clone() }
        };
        if let Err(error) = candidate.save(&kith_home()) {
            self.link = error.to_string();
            cx.notify();
            return;
        }
        *self = Self::init_view(live::spawn_server(candidate.clone()), false, window, cx);
        self.server = candidate;
    }

    fn check_server(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut() else { return };
        let form = &mut page.connection;
        let candidate = form.candidate(&self.server, cx);
        let target = candidate.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(target.test());
        });
        form.message = t("link-connecting").to_string();
        form.pending = Some(cx.spawn_in(window, async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err(t("settings-link-closed").to_string()));
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(page) = view.settings.as_mut() else { return };
                let form = &mut page.connection;
                cx.notify();
                if form.candidate(&view.server, cx) != candidate {
                    form.message.clear();
                    return;
                }
                if let Err(err) = result {
                    form.message = err;
                    return;
                }
                if !save {
                    form.message = t("settings-provider-connected").to_string();
                    return;
                }
                if let Err(err) = candidate.save(&kith_home()) {
                    form.message = err.to_string();
                    return;
                }
                *view = Self::init_view(live::spawn_server(candidate.clone()), false, window, cx);
                view.server = candidate;
            });
        }));
        cx.notify();
    }

    pub(super) fn connection_panel(&self, form: &ConnectionForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let current = if self.server.remote { self.server.url.clone() } else { Endpoint::default().base_url };
        let remote = form.remote;
        let modes = vec![
            choice(
                t("server-local"),
                !remote,
                cx.listener(|this, _, _, cx| {
                    if let Some(page) = this.settings.as_mut() {
                        page.connection.remote = false;
                        page.connection.message.clear();
                        page.connection.pending = None;
                    }
                    cx.notify();
                }),
            ),
            choice(
                t("server-remote"),
                remote,
                cx.listener(|this, _, _, cx| {
                    if let Some(page) = this.settings.as_mut() {
                        page.connection.remote = true;
                        page.connection.message.clear();
                        page.connection.pending = None;
                    }
                    cx.notify();
                }),
            ),
        ];
        let mut rows = vec![settings_row(
            &theme,
            t("settings-tab-server"),
            Some(SharedString::from(current)),
            settings_segmented_control("server-mode", &kit, modes),
        )];
        if remote {
            rows.push(settings_row(
                &theme,
                t("server-url"),
                None,
                Input::new(&form.url).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ));
            rows.push(settings_row(
                &theme,
                t("server-token"),
                Some(t("server-hint")),
                Input::new(&form.token).w(px(tokens::SETTINGS_CONTROL_WIDTH)).into_any_element(),
            ));
            if HttpSseTransport::insecure_server(&form.url.read(cx).value()) {
                rows.push(
                    div()
                        .py(px(tokens::SPACE_2))
                        .text_ui_small()
                        .text_color(theme.danger_foreground)
                        .child(t("server-insecure"))
                        .into_any_element(),
                );
            }
        }
        if std::env::var_os("KITH_URL").is_some() {
            rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.muted_foreground)
                    .child(t("server-env"))
                    .into_any_element(),
            );
        }
        rows.push(
            h_flex()
                .w_full()
                .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                .items_center()
                .justify_end()
                .gap(px(tokens::SPACE_2))
                .py(px(tokens::SETTINGS_ROW_PAD_Y))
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
            rows.push(
                div()
                    .py(px(tokens::SPACE_2))
                    .text_ui_small()
                    .text_color(theme.muted_foreground)
                    .child(form.message.clone())
                    .into_any_element(),
            );
        }
        settings_card(&theme, &kit, t("settings-tab-server"), rows)
    }
}
