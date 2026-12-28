//! Browser entry for the shared GPUI rendering spike.

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::*;
use kith_ui::theme::tokens;
use wasm_bindgen::prelude::*;

#[path = "../../kith-ui/src/spike.rs"]
mod spike;

gpui_kit::assets::icon_assets!(
    WebAssets,
    [
        ALargeSmall,
        Archive,
        ArchiveRestore,
        ArrowDown,
        ArrowLeft,
        ArrowLeftRight,
        ArrowRight,
        ArrowUp,
        ArrowUpRight,
        Asterisk,
        Ban,
        BatteryCharging,
        BatteryFull,
        BatteryLow,
        BatteryMedium,
        BatteryWarning,
        Battery,
        Bell,
        BookOpen,
        Bot,
        Brain,
        Building2,
        Calendar,
        CaseSensitive,
        ChartPie,
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        ChevronUp,
        ChevronsUpDown,
        CircleAlert,
        CircleCheck,
        CircleUser,
        CircleX,
        Clock,
        Close,
        Columns2,
        Copy,
        Cpu,
        Dash,
        Delete,
        Diff,
        Download,
        EllipsisVertical,
        Ellipsis,
        ExternalLink,
        EyeOff,
        Eye,
        FileCode,
        FileDiff,
        FilePen,
        FilePlus,
        FileText,
        File,
        Film,
        FolderClosed,
        FolderOpen,
        FolderTree,
        Folder,
        Frame,
        GalleryVerticalEnd,
        GitBranch,
        GitFork,
        Github,
        Globe,
        HardDrive,
        House,
        HeartOff,
        Heart,
        Image,
        Inbox,
        Info,
        Inspector,
        Layers,
        LayoutDashboard,
        LoaderCircle,
        Loader,
        Map,
        Maximize,
        Maximize2,
        MemoryStick,
        Menu,
        MessageSquare,
        Mic,
        Minimize,
        Minimize2,
        Minus,
        MonitorSmartphone,
        Moon,
        Network,
        Palette,
        PanelBottomOpen,
        PanelBottom,
        PanelLeftClose,
        PanelLeftOpen,
        PanelLeft,
        PanelRightClose,
        PanelRightOpen,
        PanelRight,
        PanelsTopLeft,
        Pause,
        Pencil,
        Pin,
        Play,
        Plug,
        PlugZap,
        Plus,
        Puzzle,
        QrCode,
        Redo2,
        Redo,
        RefreshCw,
        Replace,
        ResizeCorner,
        RotateCcw,
        RotateCw,
        Rows2,
        ScrollText,
        Search,
        Server,
        Settings2,
        Settings,
        ShieldCheck,
        ShieldQuestionMark,
        SlidersHorizontal,
        SortAscending,
        SortDescending,
        Sparkles,
        SquareSplitHorizontal,
        SquareTerminal,
        Square,
        StarFill,
        StarOff,
        Star,
        Sun,
        SunMoon,
        TextQuote,
        TextWrap,
        ThumbsDown,
        ThumbsUp,
        Trash,
        TriangleAlert,
        Undo2,
        Undo,
        User,
        WindowClose,
        WindowMaximize,
        WindowMinimize,
        WindowRestore,
        Wrench,
        Zap
    ]
);

thread_local! {
    static APPLICATION: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

fn title_bar() -> TitleBar {
    TitleBar::new().h(px(tokens::TITLE_BAR_HEIGHT)).pt(px(1.))
}

/// Start the browser interface or the rendering spike and wait for the window to open.
#[wasm_bindgen]
pub async fn run(spike: bool, webgl_only: bool) -> std::result::Result<(), JsValue> {
    let (ready_tx, ready_rx) = futures::channel::oneshot::channel();
    gpui_kit::platform::web_init();
    let backend = if webgl_only { WebBackendPreference::WebGl } else { WebBackendPreference::Auto };
    let platform =
        Rc::new(WebPlatform::new_with_backend_and_font_fallback(false, backend, CanvasFontFallback::EmojiAndCjk));
    let client = Arc::new(platform.fetch_http_client());
    let app = Application::with_platform(platform).with_http_client(client).with_assets(WebAssets);
    let launch = move |cx: &mut App| {
        gpui_kit::init(cx);
        let ready = if !spike {
            kith_ui::open_web(cx)
        } else {
            kith_ui::theme::register_fonts(cx);
            Theme::change(ThemeMode::Light, None, cx);
            let window = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| spike::SpikeView::new(window, cx))
            });
            cx.activate(true);
            cx.spawn(async move |_| window.await.map(|_| ()).map_err(|err| err.to_string()))
        };
        cx.spawn(async move |_| {
            let _ = ready_tx.send(ready.await);
        })
        .detach();
    };
    APPLICATION.with(|handle| *handle.borrow_mut() = Some(app.run_embedded(launch)));
    ready_rx
        .await
        .map_err(|_| JsValue::from_str("Browser graphics initialization failed"))?
        .map_err(|err| JsValue::from_str(&err))
}
