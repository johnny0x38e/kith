//! Desktop online updater UI state, events, and `AppView` helpers.

use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::{self, UiCmd};
use super::session_actions::{dialog_action_button, dialog_alert_description, dialog_alert_title};
use super::ui_prefs::UiPrefs;
use crate::theme::tokens;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::*;
use kith_client::update::{AUTO_CHECK_INTERVAL_SECS, UpdateInfo};
use std::path::PathBuf;

/// Current desktop updater state shown in Settings → About and the sidebar badge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum UpdateUiState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    Installing {
        info: UpdateInfo,
    },
    ManualReady {
        info: UpdateInfo,
        path: PathBuf,
        command: Option<String>,
    },
    Error {
        message: String,
        info: Option<UpdateInfo>,
    },
}

/// Update events emitted by the background connection pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum UpdateUiEvent {
    Checking,
    UpToDate { checked_at: i64, etag: Option<String> },
    NotModified { checked_at: i64, etag: Option<String> },
    Available { info: UpdateInfo, checked_at: i64, etag: Option<String> },
    DownloadProgress { info: UpdateInfo, downloaded: u64, total: Option<u64> },
    Installing { info: UpdateInfo },
    ManualReady { info: UpdateInfo, path: PathBuf, command: Option<String> },
    Relaunching,
    Cancelled { info: UpdateInfo },
    Failed { message: String, info: Option<UpdateInfo>, manual: bool },
}

pub(super) fn now_unix_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

pub(super) fn auto_check_disabled_by_env() -> bool {
    matches!(
        std::env::var("KITH_NO_UPDATE_CHECK").ok().as_deref().map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

pub(super) fn should_auto_check(prefs: &UiPrefs, now_secs: i64) -> bool {
    if !prefs.auto_check_updates || auto_check_disabled_by_env() {
        return false;
    }
    prefs.last_update_check_at.is_none_or(|last| now_secs.saturating_sub(last) >= AUTO_CHECK_INTERVAL_SECS)
}

impl AppView {
    /// Return the currently actionable update unless the user skipped that exact version.
    pub(super) fn visible_update(&self) -> Option<&UpdateInfo> {
        let (UpdateUiState::Available(info) | UpdateUiState::ManualReady { info, .. }) = &self.update_state else {
            return None;
        };
        if self.ui_prefs.skipped_update_version.as_deref() == Some(info.version.as_str()) {
            return None;
        }
        Some(info)
    }

    /// Count active sessions running on the local `kithd` instance.
    pub(super) fn local_active_sessions_count(&self) -> usize {
        let local_sessions = if live::service_key(&self.server) == live::LOCAL_SERVICE {
            &self.sessions
        } else {
            match self.service_views.get(live::LOCAL_SERVICE) {
                Some(view) => &view.sessions,
                None => return 0,
            }
        };
        local_sessions.iter().filter(|s| matches!(s.status.as_str(), "running" | "waiting_permission")).count()
    }

    pub(super) fn trigger_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            UpdateUiState::Checking | UpdateUiState::Downloading { .. } | UpdateUiState::Installing { .. }
        ) {
            return;
        }
        if manual {
            self.update_state = UpdateUiState::Checking;
            cx.notify();
        }
        let _ = self.cmd_tx.unbounded_send(UiCmd::CheckForUpdates {
            channel: self.ui_prefs.effective_update_channel(),
            etag: if manual { None } else { self.ui_prefs.update_etag.clone() },
            manual,
        });
    }

    pub(super) fn skip_update(&mut self, version: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_prefs.skipped_update_version = Some(version);
        self.save_ui_prefs(window, cx);
        cx.notify();
    }

    pub(super) fn trigger_update_install(&mut self, info: UpdateInfo, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.update_state, UpdateUiState::Downloading { .. } | UpdateUiState::Installing { .. }) {
            return;
        }
        if !cfg!(target_os = "linux") && self.local_active_sessions_count() > 0 {
            cx.notify();
            return;
        }
        if info.breaking_schema {
            let confirm_tx = self.cmd_tx.clone();
            let confirm_info = info.clone();
            let view = cx.entity().downgrade();
            let version = info.version.clone();
            window.open_alert_dialog(cx, move |alert, _, cx| {
                let confirm_tx = confirm_tx.clone();
                let confirm_info = confirm_info.clone();
                let view = view.clone();
                alert
                    .width(px(tokens::DIALOG_WIDTH))
                    .px(px(tokens::DIALOG_PADDING_X))
                    .py(px(tokens::DIALOG_PADDING_Y))
                    .rounded(px(tokens::CARD_RADIUS))
                    .bg(cx.theme().background)
                    .gap(px(tokens::DIALOG_SECTION_GAP))
                    .title(dialog_alert_title(t("settings-update-breaking-dialog-title")))
                    .description(dialog_alert_description(t_args(
                        "settings-update-breaking-dialog-body",
                        &[("version", version.clone().into())],
                    )))
                    .confirm()
                    .footer(
                        DialogFooter::new()
                            .child(
                                dialog_action_button(Button::new("update-breaking-cancel"))
                                    .label(t("session-checkpoint-cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                dialog_action_button(Button::new("update-breaking-confirm"))
                                    .primary()
                                    .label(t("settings-update-breaking-confirm"))
                                    .on_click(move |_, window, cx| {
                                        let info = confirm_info.clone();
                                        let _ = view.update(cx, |this, cx| {
                                            this.update_state = UpdateUiState::Downloading {
                                                info: info.clone(),
                                                downloaded: 0,
                                                total: info.asset.as_ref().map(|a| a.size),
                                            };
                                            cx.notify();
                                        });
                                        let _ =
                                            confirm_tx.unbounded_send(UiCmd::InstallUpdate { info: Box::new(info) });
                                        window.close_dialog(cx);
                                    }),
                            ),
                    )
            });
            return;
        }
        self.update_state = UpdateUiState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total: info.asset.as_ref().map(|a| a.size),
        };
        let _ = self.cmd_tx.unbounded_send(UiCmd::InstallUpdate { info: Box::new(info) });
        cx.notify();
    }

    pub(super) fn apply_update_event(&mut self, event: UpdateUiEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            UpdateUiEvent::Checking => {
                self.update_state = UpdateUiState::Checking;
            }
            UpdateUiEvent::UpToDate { checked_at, etag } => {
                self.ui_prefs.last_update_check_at = Some(checked_at);
                self.ui_prefs.update_etag = etag;
                self.update_state = UpdateUiState::UpToDate;
                self.save_ui_prefs(window, cx);
            }
            UpdateUiEvent::NotModified { checked_at, etag } => {
                self.ui_prefs.last_update_check_at = Some(checked_at);
                if etag.is_some() {
                    self.ui_prefs.update_etag = etag;
                }
                if matches!(self.update_state, UpdateUiState::Idle | UpdateUiState::Checking) {
                    self.update_state = UpdateUiState::UpToDate;
                }
                self.save_ui_prefs(window, cx);
            }
            UpdateUiEvent::Available { info, checked_at, etag } => {
                self.ui_prefs.last_update_check_at = Some(checked_at);
                self.ui_prefs.update_etag = etag;
                self.update_state = UpdateUiState::Available(info);
                self.save_ui_prefs(window, cx);
            }
            UpdateUiEvent::DownloadProgress { info, downloaded, total } => {
                self.update_state = UpdateUiState::Downloading { info, downloaded, total };
            }
            UpdateUiEvent::Installing { info } => {
                self.update_state = UpdateUiState::Installing { info };
            }
            UpdateUiEvent::ManualReady { info, path, command } => {
                self.update_state = UpdateUiState::ManualReady { info, path, command };
            }
            UpdateUiEvent::Relaunching => {
                cx.quit();
            }
            UpdateUiEvent::Cancelled { info } => {
                self.update_state = UpdateUiState::Available(info);
                super::error_ui::push_error(t("settings-update-cancelled"), window, cx);
            }
            UpdateUiEvent::Failed { message, info, manual } => {
                if manual {
                    self.update_state = UpdateUiState::Error { message, info };
                } else if matches!(self.update_state, UpdateUiState::Checking) {
                    self.update_state = UpdateUiState::Idle;
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{AUTO_CHECK_INTERVAL_SECS, UiPrefs, should_auto_check};

    #[test]
    fn should_auto_check_respects_toggle_and_cooldown() {
        let mut prefs = UiPrefs::default();
        assert!(prefs.auto_check_updates);
        assert!(should_auto_check(&prefs, 1_000_000));

        prefs.last_update_check_at = Some(1_000_000 - AUTO_CHECK_INTERVAL_SECS + 1);
        assert!(!should_auto_check(&prefs, 1_000_000));

        prefs.last_update_check_at = Some(1_000_000 - AUTO_CHECK_INTERVAL_SECS);
        assert!(should_auto_check(&prefs, 1_000_000));

        prefs.auto_check_updates = false;
        assert!(!should_auto_check(&prefs, 2_000_000));
    }
}
