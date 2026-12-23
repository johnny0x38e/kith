use super::app::AppView;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::settings::{
    action_button, choice, segmented_control, settings_card, settings_detail_row, settings_icon_button, settings_row,
    settings_segmented_control, settings_switch,
};
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::component::button::Button;
#[cfg(feature = "gpui")]
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::remote::{TailscaleMode, UpdateRemoteAccessRequest};
use std::net::IpAddr;

impl AppView {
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
            this.clear_login_link();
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
        let scheme_choices = [
            (kith_protocol::remote::RemoteScheme::Https, "HTTPS"),
            (kith_protocol::remote::RemoteScheme::Http, "HTTP"),
        ]
        .into_iter()
        .map(|(value, label)| {
            choice(
                label,
                scheme == value,
                cx.listener(move |this, _, _, cx| {
                    if scheme == value {
                        return;
                    }
                    this.clear_login_link();
                    this.local_remote_error = None;
                    let _ = this.cmd_tx.unbounded_send(UiCmd::UpdateRemote(
                        kith_protocol::remote::UpdateRemoteAccessRequest { scheme: Some(value), ..Default::default() },
                    ));
                    cx.notify();
                }),
            )
        })
        .collect();
        let scheme_control = settings_segmented_control("local-remote-scheme", &theme.kit(), scheme_choices);
        if scheme == kith_protocol::remote::RemoteScheme::Http {
            rows.push(settings_detail_row(
                theme,
                t("server-remote-scheme"),
                Some(t("server-insecure")),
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
        if let Some(error) = &self.local_remote_error {
            rows.push(
                v_flex()
                    .w_full()
                    .gap(px(tokens::SPACE_2))
                    .pb(px(tokens::SPACE_2))
                    .child(settings_row(theme, t("server-remote-access"), None, remote_access))
                    .child(super::error_ui::error_card("local-remote-error", None, error.clone().into(), theme, None))
                    .into_any_element(),
            );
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
        if enabled {
            let addresses = classify_candidate_urls(&status.candidate_urls);
            if status.candidate_urls.is_empty() {
                rows.push(settings_detail_row(
                    theme,
                    t("server-remote-addresses"),
                    Some(t("server-remote-no-address")),
                    div().into_any_element(),
                ));
            } else if !addresses.lan.is_empty() {
                let lan_rows = addresses
                    .lan
                    .iter()
                    .enumerate()
                    .map(|(index, url)| self.share_address_row(theme, url, format!("lan-{index}"), cx))
                    .collect();
                rows.push(address_group_section(theme, t("remote-access-address"), None, lan_rows));
            }
            if !addresses.other.is_empty() {
                let expanded = self.settings.as_ref().is_some_and(|page| page.show_other_remote_urls);
                let label = t_args(
                    "remote-other-addresses",
                    &[("count", kith_i18n::FluentValue::from(addresses.other.len() as i64))],
                );
                let toggle = h_flex()
                    .id("remote-other-addresses")
                    .test_support()
                    .w_full()
                    .when(expanded, |row| row.pt(px(tokens::SPACE_3)).pb(px(tokens::SPACE_1)))
                    .when(!expanded, |row| row.min_h(px(tokens::SETTINGS_ROW_COMPACT_HEIGHT)).py(px(tokens::SPACE_2)))
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .cursor_pointer()
                    .text_color(theme.kit().text_muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.show_other_remote_urls = !page.show_other_remote_urls;
                            cx.notify();
                        }
                    }))
                    .child(
                        Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                            .size(px(tokens::ICON_SIZE_SMALL))
                            .text_color(theme.kit().text_faint),
                    )
                    .child(div().min_w_0().text_ui_small().child(label));
                let mut section = v_flex().w_full().child(toggle);
                if expanded {
                    let other_rows = addresses
                        .other
                        .iter()
                        .enumerate()
                        .map(|(index, url)| self.share_address_row(theme, url, format!("other-{index}"), cx));
                    section = section
                        .child(v_flex().w_full().pb(px(tokens::SPACE_2)).gap(px(tokens::SPACE_1)).children(other_rows));
                }
                rows.push(section.into_any_element());
            }
        }
        if let Some(error) = &status.error {
            rows.push(
                div()
                    .w_full()
                    .py(px(tokens::SPACE_2))
                    .child(super::error_ui::error_card(
                        "remote-status-error",
                        Some(t("server-remote-error")),
                        error.clone().into(),
                        theme,
                        None,
                    ))
                    .into_any_element(),
            );
        }
        rows
    }

    pub(super) fn remote_access_cards(
        &self,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut cards = Vec::new();
        if let Some(status) = &self.local_remote
            && !status.loopback_url.is_empty()
        {
            let controls =
                h_flex().items_center().gap(px(tokens::SPACE_2)).child(crate::tooltip::clipboard_caption_tooltip(
                    Clipboard::new("copy-loopback-url").small().value(status.loopback_url.clone()),
                    "copy-loopback-url-tip",
                    t("server-remote-copy-address"),
                ));
            #[cfg(feature = "gpui")]
            let controls = controls.child(
                action_button(Button::new("open-local-web")).primary().label(t("remote-open-web")).on_click(
                    cx.listener(|this, _, _, _| {
                        let _ = this.cmd_tx.unbounded_send(UiCmd::OpenWeb);
                    }),
                ),
            );
            cards.push(settings_card(
                theme,
                kit,
                t("remote-local-web"),
                vec![settings_detail_row(
                    theme,
                    t("remote-local-web-address"),
                    Some(status.loopback_url.clone().into()),
                    controls.into_any_element(),
                )],
            ));
        }
        cards.push(settings_card(theme, kit, t("remote-lan"), self.local_remote_rows(theme, cx)));
        cards.push(settings_card(theme, kit, t("remote-tailscale"), self.tailscale_rows(theme, cx)));
        cards
    }

    fn share_address_row(&self, theme: &Theme, url: &str, id: String, cx: &mut Context<Self>) -> AnyElement {
        let pending = self.settings.as_ref().is_some_and(|page| page.login_link_pending);
        let origin = url.to_owned();
        let selected = self.settings.as_ref().filter(|page| page.login_link_origin.as_deref() == Some(url));
        let row = h_flex()
            .w_full()
            .min_h(px(40.))
            .items_center()
            .justify_between()
            .gap(px(tokens::SPACE_3))
            .py(px(tokens::SPACE_1))
            .child(div().flex_1().min_w_0().text_ui_medium().truncate().child(SharedString::from(url.to_owned())))
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap(px(tokens::SPACE_1))
                    .child(crate::tooltip::clipboard_caption_tooltip(
                        Clipboard::new(SharedString::from(format!("copy-{id}"))).small().value(url.to_owned()),
                        SharedString::from(format!("copy-{id}-tip")),
                        t("server-remote-copy-address"),
                    ))
                    .child(
                        settings_icon_button(
                            SharedString::from(format!("share-{id}")),
                            gpui_kit::assets::IconName::QrCode,
                            t("remote-quick-login"),
                        )
                        .disabled(pending)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(page) = &mut this.settings {
                                page.login_link = None;
                                page.login_link_origin = Some(origin.clone());
                                page.login_link_pending = true;
                                if this.cmd_tx.unbounded_send(UiCmd::ShareWeb(origin.clone())).is_err() {
                                    page.login_link_pending = false;
                                    super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                }
                            }
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element();
        let Some(page) = selected else { return row };
        let body = match &page.login_link {
            Some(link) => {
                let code = match kith_client::login_qr(&link.url) {
                    Ok(matrix) => qr_matrix(matrix),
                    Err(err) => super::error_ui::error_inline_note("login-qr-error", err.to_string().into(), theme),
                };
                v_flex()
                    .w_full()
                    .gap(px(tokens::SPACE_3))
                    .items_center()
                    .child(code)
                    .child(div().text_ui_small().text_color(theme.kit().text_muted).child(t("remote-login-expiry")))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(tokens::SPACE_1))
                            .child(crate::tooltip::clipboard_caption_tooltip(
                                Clipboard::new("copy-login-link").small().value(link.url.clone()),
                                "copy-login-link-tip",
                                t("remote-copy-login"),
                            ))
                            .child(
                                settings_icon_button("close-login-link", IconName::Close, t("remote-close-link"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_login_link();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            None => div().text_color(theme.kit().text_muted).child(t("remote-login-generating")).into_any_element(),
        };
        v_flex().w_full().child(row).child(div().py(px(tokens::SPACE_3)).child(body)).into_any_element()
    }

    fn tailscale_rows(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let status = self.local_remote.as_ref().map(|remote| &remote.tailscale);
        let pending = self.settings.as_ref().is_some_and(|page| page.tailscale_pending);
        let refresh = settings_icon_button("refresh-tailscale", IconName::RefreshCw, t("remote-refresh"))
            .disabled(pending)
            .on_click(cx.listener(|this, _, _, cx| {
                this.clear_login_link();
                if let Some(page) = &mut this.settings {
                    page.tailscale_pending = this.cmd_tx.unbounded_send(UiCmd::RefreshRemote).is_ok();
                }
                cx.notify();
            }))
            .into_any_element();
        let mut rows = vec![settings_detail_row(theme, t("remote-tailscale-hint"), None, refresh)];
        let Some(status) = status else {
            return rows;
        };
        if status.available {
            let choices = [
                (TailscaleMode::Off, "remote-tailscale-off"),
                (TailscaleMode::Serve, "remote-tailscale-serve"),
                (TailscaleMode::Funnel, "remote-tailscale-funnel"),
            ]
            .into_iter()
            .map(|(mode, label)| {
                choice(
                    t(label),
                    mode == status.mode,
                    cx.listener(move |this, _, _, cx| {
                        this.clear_login_link();
                        if let Some(page) = &mut this.settings {
                            page.tailscale_pending = this
                                .cmd_tx
                                .unbounded_send(UiCmd::UpdateRemote(UpdateRemoteAccessRequest {
                                    tailscale_mode: Some(mode),
                                    ..Default::default()
                                }))
                                .is_ok();
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();
            let mut mode_section = v_flex().w_full().child(settings_detail_row(
                theme,
                t("remote-tailscale-mode"),
                Some(t("remote-tailscale-mode-hint")),
                segmented_control("tailscale-mode", &theme.kit(), choices, pending),
            ));
            if pending {
                mode_section = mode_section.child(
                    div()
                        .pb(px(tokens::SPACE_3))
                        .text_ui_small()
                        .text_color(theme.kit().text_muted)
                        .child(t("remote-tailscale-updating")),
                );
            } else if let Some(url) = &status.url {
                mode_section = mode_section.child(div().pb(px(tokens::SPACE_2)).child(self.share_address_row(
                    theme,
                    url,
                    "tailscale".into(),
                    cx,
                )));
            }
            rows.push(mode_section.into_any_element());
        }
        // The direct tunnel address only works while the LAN/direct listener is open.
        let direct = self
            .local_remote
            .as_ref()
            .filter(|remote| remote.enabled)
            .map(|remote| classify_candidate_urls(&remote.candidate_urls).tailscale_direct)
            .unwrap_or_default();
        if !direct.is_empty() {
            let direct_rows = direct
                .iter()
                .enumerate()
                .map(|(index, url)| self.share_address_row(theme, url, format!("tailscale-direct-{index}"), cx))
                .collect();
            rows.push(address_group_section(
                theme,
                t("remote-tailscale-direct"),
                Some(t("remote-tailscale-direct-hint")),
                direct_rows,
            ));
        }
        if let Some(error) = &status.error {
            let control = https_link(error).map(|url| {
                action_button(Button::new("open-tailscale-error-link"))
                    .icon(IconName::ExternalLink)
                    .label(t("remote-open-web"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element()
            });
            rows.push(
                div()
                    .w_full()
                    .py(px(tokens::SPACE_2))
                    .child(super::error_ui::error_card(
                        "tailscale-status-error",
                        Some(t("server-remote-error")),
                        error.clone().into(),
                        theme,
                        control,
                    ))
                    .into_any_element(),
            );
        }
        rows
    }

    pub(super) fn clear_login_link(&mut self) {
        if let Some(page) = &mut self.settings {
            page.login_link = None;
            page.login_link_pending = false;
            page.login_link_origin = None;
        }
    }
}

/// Candidate remote addresses grouped by how another device reaches them.
#[derive(Default)]
struct CandidateUrls<'a> {
    /// Ordinary LAN addresses.
    lan: Vec<&'a str>,
    /// Tailscale IPv4 addresses (100.64.0.0/10), reachable straight through the encrypted tunnel.
    tailscale_direct: Vec<&'a str>,
    /// Tailscale IPv6, proxy/benchmark (198.18.0.0/15), link-local, and other unique-local IPv6 addresses.
    other: Vec<&'a str>,
}

fn classify_candidate_urls(urls: &[String]) -> CandidateUrls<'_> {
    let mut groups = CandidateUrls::default();
    for url in urls {
        let group = match url_host_ip(url) {
            Some(IpAddr::V4(ip)) => {
                let [a, b, ..] = ip.octets();
                if a == 100 && (b & 0xc0) == 64 {
                    &mut groups.tailscale_direct
                } else if (a == 198 && (b & 0xfe) == 18) || (a == 169 && b == 254) {
                    &mut groups.other
                } else {
                    &mut groups.lan
                }
            }
            Some(IpAddr::V6(ip)) => {
                let [first, ..] = ip.segments();
                // Unique-local (fc00::/7) covers the Tailscale IPv6 range and proxy interfaces; link-local is fe80::/10.
                if (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 {
                    &mut groups.other
                } else {
                    &mut groups.lan
                }
            }
            None => &mut groups.lan,
        };
        group.push(url);
    }
    groups
}

/// Parses the host of `scheme://host:port` (IPv6 hosts are bracketed) when it is an IP address.
fn url_host_ip(url: &str) -> Option<IpAddr> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next()?
    } else {
        authority.rsplit_once(':').map_or(authority, |(host, _)| host)
    };
    host.parse().ok()
}

/// First `https://` link in a message, without trailing sentence punctuation.
fn https_link(message: &str) -> Option<String> {
    let start = message.find("https://")?;
    let link = message[start..].split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>')).next()?;
    let link = link.trim_end_matches(['.', ',', ';', ':', ')', ']']);
    (link.len() > "https://".len()).then(|| link.to_owned())
}

/// Heading paired with its address rows inside one card slot without internal dividers.
fn address_group_section(
    theme: &Theme,
    label: SharedString,
    hint: Option<SharedString>,
    items: Vec<AnyElement>,
) -> AnyElement {
    let kit = theme.kit();
    v_flex()
        .w_full()
        .pb(px(tokens::SPACE_2))
        .child(
            v_flex()
                .w_full()
                .pt(px(tokens::SPACE_3))
                .pb(px(tokens::SPACE_1))
                .gap(px(tokens::SPACE_0_5))
                .child(div().text_caption().font_weight(FontWeight::MEDIUM).text_color(kit.text_muted).child(label))
                .when_some(hint, |column, hint| {
                    column.child(div().text_caption().text_color(kit.text_faint).child(hint))
                }),
        )
        .child(v_flex().w_full().gap(px(tokens::SPACE_1)).children(items))
        .into_any_element()
}

/// QR modules deliberately use black on white, including the quiet zone in dark themes.
fn qr_matrix(matrix: Vec<Vec<bool>>) -> AnyElement {
    let mut code = v_flex().flex_none().bg(rgb(0xffffff));
    for modules in matrix {
        let mut row = h_flex().h(px(4.));
        let mut start = 0;
        while start < modules.len() {
            let dark = modules[start];
            let mut end = start + 1;
            while end < modules.len() && modules[end] == dark {
                end += 1;
            }
            row = row.child(div().flex_none().w(px((end - start) as f32 * 4.)).h(px(4.)).bg(rgb(if dark {
                0x000000
            } else {
                0xffffff
            })));
            start = end;
        }
        code = code.child(row);
    }
    code.into_any_element()
}
