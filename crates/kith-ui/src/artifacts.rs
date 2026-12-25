//! Shared artifact helpers and the left-side aggregated Artifacts page (K-212).

use super::app::AppView;
use super::empty::empty_state;
use super::i18n::{t, t_args};
use super::live::UiCmd;
use super::tooltip::CaptionTooltipExt as _;
use crate::theme::{KithTextStyle as _, KithTheme as _, KithTokens, tokens};
use gpui_kit::assets::IconName as LucideIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kith_protocol::artifact::{Artifact, ArtifactKind};
use kith_protocol::ids::{ProjectId, SessionId, ToolCallId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use time::{OffsetDateTime, UtcOffset};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ArtifactPreviewState {
    Loading,
    Image(Arc<gpui_kit::Image>),
    Text(String),
    Binary { file_name: String, size: usize },
    Error(String),
}

pub(super) struct ArtifactsPage {
    pub(super) kind_filter: Option<ArtifactKind>,
    pub(super) project_filter: Option<ProjectId>,
    pub(super) search: Entity<InputState>,
    /// 1-based current page of the aggregated list.
    pub(super) page: usize,
}

/// Rows per page on the aggregated Artifacts page.
pub(super) const ARTIFACTS_PAGE_SIZE: usize = 20;

impl ArtifactsPage {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("artifacts-search-placeholder")));
        Self { kind_filter: None, project_filter: None, search, page: 1 }
    }
}

/// Number of 1-based pages needed for `total` items.
pub(super) fn artifact_page_count(total: usize) -> usize {
    total.div_ceil(ARTIFACTS_PAGE_SIZE).max(1)
}

/// Items of the requested 1-based `page`, clamped to the available pages.
pub(super) fn artifact_page_slice(items: &[Artifact], page: usize) -> &[Artifact] {
    let pages = artifact_page_count(items.len());
    let page = page.clamp(1, pages);
    let start = (page - 1).saturating_mul(ARTIFACTS_PAGE_SIZE);
    let end = start.saturating_add(ARTIFACTS_PAGE_SIZE).min(items.len());
    items.get(start..end).unwrap_or(&[])
}

pub(super) fn artifact_kind_icon(kind: ArtifactKind) -> LucideIconName {
    match kind {
        ArtifactKind::Image => LucideIconName::Image,
        ArtifactKind::Document => LucideIconName::FileText,
        ArtifactKind::Media => LucideIconName::Film,
        ArtifactKind::Code => LucideIconName::FileCode,
        ArtifactKind::Link => LucideIconName::ExternalLink,
        ArtifactKind::Other => LucideIconName::File,
    }
}

pub(super) fn artifact_kind_key(kind: ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::Image => "artifacts-kind-image",
        ArtifactKind::Document => "artifacts-kind-document",
        ArtifactKind::Media => "artifacts-kind-media",
        ArtifactKind::Code => "artifacts-kind-code",
        ArtifactKind::Link => "artifacts-kind-link",
        ArtifactKind::Other => "artifacts-kind-other",
    }
}

pub(super) fn format_artifact_time(ms: i64) -> String {
    let nanos = i128::from(ms) * 1_000_000;
    let Ok(utc) = OffsetDateTime::from_unix_timestamp_nanos(nanos) else {
        return String::new();
    };
    let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    let dt = utc.to_offset(offset);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", dt.year(), dt.month() as u8, dt.day(), dt.hour(), dt.minute())
}

pub(super) fn format_file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// Directory that the system file manager should open for a local artifact path.
pub(super) fn artifact_containing_dir(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(path).to_path_buf()
    }
}

pub(super) fn image_format_for_media_type(media_type: &str) -> Option<ImageFormat> {
    match media_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" | "image/jpg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::Webp),
        "image/svg+xml" => Some(ImageFormat::Svg),
        _ => None,
    }
}

pub(super) fn merge_artifact_list(existing: &mut Vec<Artifact>, incoming: Vec<Artifact>) {
    for item in incoming {
        if let Some(slot) = existing.iter_mut().find(|cur| {
            cur.id == item.id
                || (cur.kind == item.kind && cur.target == item.target && cur.session_id == item.session_id)
        }) {
            if item.updated_at >= slot.updated_at {
                *slot = item;
            }
        } else {
            existing.push(item);
        }
    }
    existing.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.created_at.cmp(&a.created_at)));
}

pub(super) fn filtered_artifacts(
    items: &[Artifact],
    kind: Option<ArtifactKind>,
    project_id: Option<&ProjectId>,
    query: &str,
) -> Vec<Artifact> {
    let needle = query.trim().to_ascii_lowercase();
    let mut out: Vec<Artifact> = items
        .iter()
        .filter(|item| {
            if let Some(k) = kind
                && item.kind != k
            {
                return false;
            }
            if let Some(pid) = project_id
                && item.project_id.as_ref() != Some(pid)
            {
                return false;
            }
            needle.is_empty()
                || item.title.to_ascii_lowercase().contains(&needle)
                || item.target.to_ascii_lowercase().contains(&needle)
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.created_at.cmp(&a.created_at)));
    out
}

pub(super) fn artifacts_for_tool_calls<'a>(items: &'a [Artifact], call_ids: &[&ToolCallId]) -> Vec<&'a Artifact> {
    if call_ids.is_empty() {
        return Vec::new();
    }
    items.iter().filter(|item| item.tool_call_id.as_ref().is_some_and(|id| call_ids.contains(&id))).collect()
}

#[cfg(target_family = "wasm")]
pub(super) fn trigger_browser_download(file_name: &str, media_type: &str, bytes: &[u8]) {
    use wasm_bindgen::JsCast as _;
    let parts = js_sys::Array::new();
    let arr = js_sys::Uint8Array::from(bytes);
    parts.push(&arr.buffer());
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(media_type);
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    if let Some(doc) = web_sys::window().and_then(|w| w.document())
        && let Ok(elem) = doc.create_element("a")
        && let Ok(anchor) = elem.dyn_into::<web_sys::HtmlAnchorElement>()
    {
        anchor.set_href(&url);
        anchor.set_download(file_name);
        anchor.click();
    }
    let _ = web_sys::Url::revoke_object_url(&url);
}

impl AppView {
    pub(super) fn is_local_desktop(&self) -> bool {
        // `file_tree.remote` lags behind service switches (it is only synced
        // when a cwd is set), so decide from the shown server instead.
        #[cfg(feature = "gpui")]
        {
            !self.server.remote
        }
        #[cfg(not(feature = "gpui"))]
        {
            !cfg!(target_family = "wasm") && !self.file_tree.remote
        }
    }

    pub(super) fn open_artifacts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.mobile.dismiss_overlay();
        if self.artifacts_page.is_none() {
            let page = ArtifactsPage::new(window, cx);
            let search = page.search.clone();
            let sub = cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(p) = &mut this.artifacts_page
                {
                    p.page = 1;
                }
                cx.notify();
            });
            self.artifacts_search_sub = Some(sub);
            self.artifacts_page = Some(page);
        }
        let _ = self.cmd_tx.unbounded_send(UiCmd::ListAllArtifacts);
        cx.notify();
    }

    pub(super) fn close_artifacts(&mut self, cx: &mut Context<Self>) {
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        cx.notify();
    }

    pub(super) fn artifact_local_path(&self, artifact: &Artifact) -> Option<PathBuf> {
        if artifact.kind == ArtifactKind::Link {
            return None;
        }
        // Prefer the session root + relative target: `absolute_path` was
        // canonicalized on the machine that produced it and may not exist
        // here (different mount, moved repo), which made `open` fail with
        // LaunchServices error -50. Only trust the stored absolute path when
        // it actually exists on this machine.
        if let Some(root) = self.file_tree.root() {
            let joined = root.join(&artifact.target);
            if joined.exists() {
                return Some(joined);
            }
        }
        if let Some(abs) = artifact.absolute_path.as_deref().filter(|path| !path.is_empty()) {
            let path = PathBuf::from(abs);
            if path.exists() {
                return Some(path);
            }
        }
        self.file_tree.root().map(|root| root.join(&artifact.target))
    }

    pub(super) fn open_artifact(&mut self, artifact: &Artifact, _window: &mut Window, cx: &mut Context<Self>) {
        if artifact.kind == ArtifactKind::Link {
            open_url(&artifact.target, cx);
            return;
        }
        if self.is_local_desktop()
            && let Some(path) = self.artifact_local_path(artifact)
        {
            if path.exists() {
                cx.open_with_system(&path);
            } else {
                super::error_ui::push_error(
                    t_args("files-open-missing", &[("path", artifact.target.clone().into())]),
                    _window,
                    cx,
                );
            }
            return;
        }
        // Web and remote Desktop: switch to the owning session if needed and open a preview/download tab.
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        if self.current.as_ref() != Some(&artifact.session_id) {
            self.open_session(artifact.session_id.clone(), cx);
        }
        let tab = super::tabs::TabKind::Artifact {
            artifact_id: Some(artifact.id.clone()),
            rel_path: artifact.target.clone(),
        };
        self.open_content(tab, cx);
        self.request_artifact_preview(artifact);
        cx.notify();
    }

    pub(super) fn reveal_artifact_dir(&self, artifact: &Artifact, cx: &mut Context<Self>) {
        if !self.is_local_desktop() {
            return;
        }
        let Some(path) = self.artifact_local_path(artifact) else {
            return;
        };
        cx.open_with_system(&artifact_containing_dir(&path));
    }

    pub(super) fn open_artifact_session(&mut self, session_id: SessionId, cx: &mut Context<Self>) {
        self.artifacts_page = None;
        self.artifacts_search_sub = None;
        self.open_session(session_id, cx);
    }

    pub(super) fn request_artifact_preview(&mut self, artifact: &Artifact) {
        if artifact.kind == ArtifactKind::Link {
            return;
        }
        if matches!(
            artifact.kind,
            ArtifactKind::Image
                | ArtifactKind::Document
                | ArtifactKind::Code
                | ArtifactKind::Media
                | ArtifactKind::Other
        ) && !self.artifact_previews.contains_key(&artifact.id)
        {
            self.artifact_previews.insert(artifact.id.clone(), ArtifactPreviewState::Loading);
            let _ = self.cmd_tx.unbounded_send(UiCmd::FetchArtifactContent {
                id: artifact.id.clone(),
                name: artifact.title.clone(),
                download: false,
            });
        }
    }

    pub(super) fn download_artifact(&mut self, artifact: &Artifact, cx: &mut Context<Self>) {
        if artifact.kind == ArtifactKind::Link {
            open_url(&artifact.target, cx);
            return;
        }
        self.artifact_previews.entry(artifact.id.clone()).or_insert(ArtifactPreviewState::Loading);
        let _ = self.cmd_tx.unbounded_send(UiCmd::FetchArtifactContent {
            id: artifact.id.clone(),
            name: artifact.title.clone(),
            download: true,
        });
        cx.notify();
    }

    pub(super) fn render_artifacts_page(
        &self,
        page: &ArtifactsPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let search_query = page.search.read(cx).value().to_string();
        let items =
            filtered_artifacts(&self.all_artifacts, page.kind_filter, page.project_filter.as_ref(), &search_query);
        let count = t_args("items-count", &[("n", (items.len() as i64).into())]);

        let title_group = h_flex()
            .min_w_0()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(div().text_title().truncate().child(t("artifacts-title")))
            .child(div().flex_none().text_caption().text_color(kit.text_faint).child(count));
        let header_right = h_flex()
            .flex_none()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .child(
                Button::new("artifacts-refresh")
                    .ghost()
                    .small()
                    .icon(LucideIconName::RefreshCw)
                    .caption_tooltip(t("artifacts-refresh"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.cmd_tx.unbounded_send(UiCmd::ListAllArtifacts);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("artifacts-close")
                    .ghost()
                    .small()
                    .icon(LucideIconName::Close)
                    .caption_tooltip(t("artifacts-back-to-chat"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_artifacts(cx))),
            );
        let header_row = h_flex()
            .w_full()
            .h_full()
            .items_center()
            .justify_between()
            .px(px(tokens::SPACE_3))
            .gap(px(tokens::SPACE_2))
            .child(title_group)
            .child(header_right);
        let header = super::chrome::column_bar(
            div().id("artifacts-page-bar"),
            theme.background,
            false,
            false,
            window,
            header_row,
        );

        // Links are references, not artifacts, so there is no link filter.
        let kind_options: [(Option<ArtifactKind>, &'static str); 6] = [
            (None, "artifacts-filter-all"),
            (Some(ArtifactKind::Image), "artifacts-kind-image"),
            (Some(ArtifactKind::Document), "artifacts-kind-document"),
            (Some(ArtifactKind::Media), "artifacts-kind-media"),
            (Some(ArtifactKind::Code), "artifacts-kind-code"),
            (Some(ArtifactKind::Other), "artifacts-kind-other"),
        ];
        let mut filter_bar = h_flex().w_full().min_w_0().flex_wrap().items_center().gap(px(tokens::SPACE_1));
        for (idx, (kind, key)) in kind_options.into_iter().enumerate() {
            let selected = page.kind_filter == kind;
            filter_bar = filter_bar.child(
                h_flex()
                    .id(("artifacts-kind", idx))
                    .test_support()
                    .h(px(tokens::TAB_HEIGHT))
                    .px(px(tokens::SPACE_2))
                    .items_center()
                    .rounded(px(tokens::CONTROL_RADIUS))
                    .cursor_pointer()
                    .text_ui_small()
                    .when(selected, |chip| {
                        chip.bg(theme.sidebar_accent).text_color(theme.foreground).font_weight(FontWeight::MEDIUM)
                    })
                    .when(!selected, |chip| {
                        chip.text_color(theme.kit().text_muted)
                            .hover(|style| style.bg(theme.sidebar_accent.opacity(0.7)).text_color(theme.foreground))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.artifacts_page {
                            page.kind_filter = kind;
                            page.page = 1;
                        }
                        cx.notify();
                    }))
                    .child(t(key)),
            );
        }

        let project_label = page
            .project_filter
            .as_ref()
            .and_then(|pid| self.projects.iter().find(|p| &p.id == pid))
            .map_or_else(|| t("artifacts-all-projects"), |p| p.name.clone().into());
        let view = cx.entity().downgrade();
        let projects = self.projects.clone();
        let selected_project = page.project_filter.clone();
        let project_button = super::settings::dropdown_trigger("artifacts-project-filter", project_label, &kit)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                let view_none = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("artifacts-all-projects")).checked(selected_project.is_none()).on_click(
                        move |_, _, cx| {
                            let _ = view_none.update(cx, |this, cx| {
                                if let Some(p) = &mut this.artifacts_page {
                                    p.project_filter = None;
                                    p.page = 1;
                                }
                                cx.notify();
                            });
                        },
                    ),
                );
                for project in &projects {
                    let view_p = view.clone();
                    let pid = project.id.clone();
                    let checked = selected_project.as_ref() == Some(&pid);
                    menu = menu.item(PopupMenuItem::new(project.name.clone()).checked(checked).on_click(
                        move |_, _, cx| {
                            let pid = pid.clone();
                            let _ = view_p.update(cx, |this, cx| {
                                if let Some(p) = &mut this.artifacts_page {
                                    p.project_filter = Some(pid);
                                    p.page = 1;
                                }
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
            });

        let toolbar = v_flex()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_3))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .child(div().flex_1().min_w_0().child(Input::new(&page.search)))
                    .child(project_button),
            )
            .child(filter_bar);

        let page_count = artifact_page_count(items.len());
        let current_page = page.page.clamp(1, page_count);
        let list_body = if items.is_empty() {
            div().flex_1().min_h_0().child(empty_state(IconName::Inbox, t("artifacts-empty"))).into_any_element()
        } else {
            let rows: Vec<AnyElement> = artifact_page_slice(&items, current_page)
                .iter()
                .enumerate()
                .map(|(index, artifact)| self.render_artifact_list_row(index, artifact, true, &theme, &kit, cx))
                .collect();
            let list = v_flex().w_full().gap(px(tokens::SPACE_0_5)).children(rows);
            let view = cx.entity().downgrade();
            let pager = h_flex().w_full().justify_center().pt(px(tokens::SPACE_2)).child(
                gpui_kit::component::pagination::Pagination::new("artifacts-pagination")
                    .current_page(current_page)
                    .total_pages(page_count)
                    .on_click(move |page, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(p) = &mut this.artifacts_page {
                                p.page = *page;
                            }
                            cx.notify();
                        });
                    }),
            );
            v_flex()
                .w_full()
                .flex_1()
                .min_h_0()
                .child(div().id("artifacts-page-scroll").flex_1().min_h_0().overflow_y_scroll().child(list))
                .child(pager)
                .into_any_element()
        };

        let content = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .px(px(tokens::SETTINGS_CONTENT_INSET))
            .pt(px(tokens::SPACE_4))
            .pb(px(tokens::SPACE_4))
            .gap(px(tokens::SPACE_4))
            .child(toolbar)
            .child(list_body);

        v_flex().size_full().min_w_0().bg(theme.background).child(header).child(content).into_any_element()
    }

    pub(super) fn render_artifact_list_row(
        &self,
        index: usize,
        artifact: &Artifact,
        show_session_badge: bool,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let time = format_artifact_time(artifact.created_at);
        let kind_label = t(artifact_kind_key(artifact.kind));
        let project_name = artifact
            .project_id
            .as_ref()
            .and_then(|pid| self.projects.iter().find(|p| &p.id == pid))
            .map(|p| p.name.clone());
        let session_title = if show_session_badge {
            self.sessions.iter().find(|s| s.id == artifact.session_id).and_then(|s| s.title.clone())
        } else {
            None
        };

        let click_art = artifact.clone();
        let action_art = artifact.clone();
        let reveal_art = artifact.clone();
        let download_art = artifact.clone();
        let session_id = artifact.session_id.clone();
        let local = self.is_local_desktop();
        let can_reveal = local && self.artifact_local_path(artifact).is_some();

        let mut actions = h_flex()
            .flex_none()
            .items_center()
            .gap(px(tokens::SPACE_0_5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if local || artifact.kind == ArtifactKind::Link {
            actions = actions.child(
                Button::new(("artifact-open", index))
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .caption_tooltip(t("files-open-external"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_artifact(&action_art, window, cx);
                    })),
            );
        } else {
            actions = actions.child(
                Button::new(("artifact-preview", index))
                    .ghost()
                    .small()
                    .icon(LucideIconName::Eye)
                    .caption_tooltip(t("artifacts-preview"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_artifact(&action_art, window, cx);
                    })),
            );
            actions = actions.child(
                Button::new(("artifact-download", index))
                    .ghost()
                    .small()
                    .icon(LucideIconName::Download)
                    .caption_tooltip(t("artifacts-download"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.download_artifact(&download_art, cx);
                    })),
            );
        }
        if can_reveal {
            actions = actions.child(
                Button::new(("artifact-reveal", index))
                    .ghost()
                    .small()
                    .icon(IconName::FolderOpen)
                    .caption_tooltip(t("artifacts-reveal-folder"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.reveal_artifact_dir(&reveal_art, cx);
                    })),
            );
        }
        if show_session_badge {
            actions = actions.child(
                Button::new(("artifact-session", index))
                    .ghost()
                    .small()
                    .icon(LucideIconName::MessageSquare)
                    .caption_tooltip(t("artifacts-open-session"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_artifact_session(session_id.clone(), cx);
                    })),
            );
        }

        let icon = div()
            .flex_none()
            .size(px(tokens::SPACE_8))
            .rounded(px(tokens::CONTROL_RADIUS))
            .bg(kit.layer_02)
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(artifact_kind_icon(artifact.kind))
                    .size(px(tokens::SPACE_4))
                    .text_color(theme.kit().text_muted),
            );
        let mut meta_parts = vec![artifact.target.clone()];
        if let Some(proj) = project_name {
            meta_parts.push(proj);
        }
        if let Some(sess) = session_title {
            meta_parts.push(sess);
        }
        let info = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(div().truncate().text_ui_medium().child(artifact.title.clone()))
            .child(div().truncate().text_caption().text_color(theme.kit().text_muted).child(meta_parts.join(" · ")));

        let trailing = h_flex()
            .flex_none()
            .items_center()
            .gap(px(tokens::SPACE_2))
            .child(div().flex_none().text_caption().text_color(kit.text_faint).child(format!("{kind_label} · {time}")))
            .child(actions);

        let left = h_flex().flex_1().min_w_0().items_center().gap(px(tokens::SPACE_3)).child(icon).child(info);
        h_flex()
            .id(("artifact-row", index))
            .test_support()
            .w_full()
            .min_w_0()
            .min_h(px(tokens::SETTINGS_ROW_TALL_HEIGHT))
            .items_center()
            .justify_between()
            .gap(px(tokens::SPACE_3))
            .px(px(tokens::SPACE_3))
            .py(px(tokens::SPACE_2))
            .rounded(px(tokens::CONTROL_RADIUS))
            .cursor_pointer()
            .hover(|style| style.bg(theme.sidebar_accent.opacity(0.7)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_artifact(&click_art, window, cx);
            }))
            .child(left)
            .child(trailing)
            .into_any_element()
    }
}

fn open_url(url: &str, cx: &mut Context<AppView>) {
    cx.open_url(url);
}

#[cfg(test)]
mod tests {
    // Plain imports instead of `use super::*`: the parent glob-imports `gpui_kit::*`, whose `test`
    // macro would otherwise shadow Rust's `#[test]` and recurse (K-262).
    use super::{
        ArtifactKind, ProjectId, artifact_containing_dir, artifacts_for_tool_calls, filtered_artifacts,
        format_artifact_time, format_file_size,
    };
    use kith_protocol::artifact::{Artifact, ArtifactSource};
    use kith_protocol::ids::{ArtifactId, SessionId, ToolCallId};
    use std::path::{Path, PathBuf};

    fn sample_artifact(
        id: &str,
        session: &str,
        project: Option<&str>,
        kind: ArtifactKind,
        target: &str,
        ts: i64,
    ) -> Artifact {
        Artifact {
            id: ArtifactId::new(id),
            session_id: SessionId::new(session),
            project_id: project.map(ProjectId::new),
            kind,
            source: ArtifactSource::Write,
            target: target.to_owned(),
            title: target.rsplit('/').next().unwrap_or(target).to_owned(),
            absolute_path: Some(format!("/repo/{target}")),
            tool_call_id: None,
            entry_id: None,
            size_bytes: Some(42),
            created_at: ts,
            updated_at: ts,
        }
    }

    #[test]
    fn filters_artifacts_by_kind_project_and_search_query() {
        let items = vec![
            sample_artifact("a1", "s1", Some("p1"), ArtifactKind::Image, "charts/sales.png", 200),
            sample_artifact("a2", "s1", Some("p1"), ArtifactKind::Document, "docs/spec.md", 300),
            sample_artifact("a3", "s2", Some("p2"), ArtifactKind::Link, "https://example.com", 100),
        ];
        let by_img = filtered_artifacts(&items, Some(ArtifactKind::Image), None, "");
        assert_eq!(by_img.len(), 1);
        assert_eq!(by_img[0].id.as_str(), "a1");

        let by_p1 = filtered_artifacts(&items, None, Some(&ProjectId::new("p1")), "");
        assert_eq!(by_p1.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["a2", "a1"]);

        let by_query = filtered_artifacts(&items, None, None, "spec");
        assert_eq!(by_query.len(), 1);
        assert_eq!(by_query[0].id.as_str(), "a2");
    }

    #[test]
    fn matches_in_chat_tool_artifacts() {
        let mut file_art = sample_artifact("a1", "s1", None, ArtifactKind::Document, "out.md", 100);
        file_art.tool_call_id = Some(ToolCallId::new("call_7"));
        let mut link_art = sample_artifact("a2", "s1", None, ArtifactKind::Link, "https://kith.dev", 200);
        link_art.source = ArtifactSource::Message;
        let items = vec![file_art, link_art];

        let tool_hits = artifacts_for_tool_calls(&items, &[&ToolCallId::new("call_7")]);
        assert_eq!(tool_hits.len(), 1);
        assert_eq!(tool_hits[0].id.as_str(), "a1");
    }

    #[test]
    fn formats_sizes_and_timestamps() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(2 * 1024 * 1024), "2.0 MB");
        assert!(format_artifact_time(0).len() >= 10);
    }

    #[test]
    fn containing_dir_uses_parent_for_files() {
        assert_eq!(artifact_containing_dir(Path::new("/repo/charts/sales.png")), PathBuf::from("/repo/charts"));
        assert_eq!(artifact_containing_dir(Path::new("sales.png")), PathBuf::from("sales.png"));
    }

    #[test]
    fn paginates_aggregated_artifacts_twenty_per_page() {
        use super::{ARTIFACTS_PAGE_SIZE, artifact_page_count, artifact_page_slice};
        let items: Vec<Artifact> = (0..45)
            .map(|i| sample_artifact(&format!("a{i}"), "s1", None, ArtifactKind::Document, &format!("f{i}.md"), i))
            .collect();
        assert_eq!(ARTIFACTS_PAGE_SIZE, 20);
        assert_eq!(artifact_page_count(0), 1);
        assert_eq!(artifact_page_count(20), 1);
        assert_eq!(artifact_page_count(21), 2);
        assert_eq!(artifact_page_count(45), 3);
        assert_eq!(artifact_page_slice(&items, 1)[0].id.as_str(), "a0");
        assert_eq!(artifact_page_slice(&items, 1).len(), 20);
        assert_eq!(artifact_page_slice(&items, 2)[0].id.as_str(), "a20");
        assert_eq!(artifact_page_slice(&items, 3).len(), 5);
        // Out-of-range pages clamp to the last page.
        assert_eq!(artifact_page_slice(&items, 9).len(), 5);
        assert_eq!(artifact_page_slice(&[], 1).len(), 0);
    }
}
