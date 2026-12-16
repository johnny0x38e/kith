//! Browser entry for the shared GPUI rendering spike.

#![cfg(target_arch = "wasm32")]

use std::borrow::Cow;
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
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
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
        Close,
        Columns2,
        Copy,
        Cpu,
        Dash,
        Delete,
        EllipsisVertical,
        Ellipsis,
        ExternalLink,
        EyeOff,
        Eye,
        FileText,
        File,
        FolderClosed,
        FolderOpen,
        Folder,
        Frame,
        GalleryVerticalEnd,
        Github,
        Globe,
        HardDrive,
        HeartOff,
        Heart,
        Inbox,
        Info,
        Inspector,
        Layers,
        LayoutDashboard,
        LoaderCircle,
        Loader,
        Map,
        Maximize,
        MemoryStick,
        Menu,
        MessageSquare,
        Mic,
        Minimize,
        Minus,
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
        Pause,
        Play,
        Plus,
        Redo2,
        Redo,
        RefreshCw,
        Replace,
        ResizeCorner,
        RotateCw,
        Search,
        Settings2,
        Settings,
        ShieldCheck,
        ShieldQuestionMark,
        SortAscending,
        SortDescending,
        SquareTerminal,
        Square,
        StarFill,
        StarOff,
        Star,
        Sun,
        ThumbsDown,
        ThumbsUp,
        TriangleAlert,
        Undo2,
        Undo,
        User,
        WindowClose,
        WindowMaximize,
        WindowMinimize,
        WindowRestore,
        Zap
    ]
);

thread_local! {
    static APPLICATION: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

fn title_bar() -> TitleBar {
    TitleBar::new().h(px(tokens::TITLE_BAR_HEIGHT)).pt(px(1.))
}

/// Start the browser interface or the rendering spike.
#[wasm_bindgen]
pub fn run(spike: bool) {
    gpui_kit::platform::web_init();
    let platform = Rc::new(WebPlatform::new_with_backend_and_font_fallback(
        false,
        WebBackendPreference::Auto,
        CanvasFontFallback::EmojiAndCjk,
    ));
    let client = Arc::new(platform.fetch_http_client());
    let app = Application::with_platform(platform).with_http_client(client).with_assets(WebAssets);
    let launch = move |cx: &mut App| {
        gpui_kit::init(cx);
        let fonts: Vec<Cow<'static, [u8]>> = vec![
            Cow::Borrowed(include_bytes!("../fonts/NotoSansSC-Regular-subset.ttf")),
            Cow::Borrowed(include_bytes!("../fonts/IBMPlexSans-Regular.ttf")),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            log_error(error);
            return;
        }
        Theme::change(ThemeMode::Light, None, cx);
        if !spike {
            kith_ui::open_web(cx);
            return;
        }
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| spike::SpikeView::new(window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    };
    APPLICATION.with(|handle| *handle.borrow_mut() = Some(app.run_embedded(launch)));
}

fn log_error(error: impl std::fmt::Display) {
    eprintln!("could not load spike fonts: {error}");
}
