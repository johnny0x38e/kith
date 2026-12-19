//! OS brand marks for the service menu. Linux distribution marks come from Simple Icons (CC0).
//! The Windows mark is a simple four-pane glyph; Simple Icons no longer ships that logo.

use gpui_kit::component::Icon;
use gpui_kit::{Hsla, Styled as _, px, rgba};

pub(super) fn os_icon(os_id: &str, size: f32, fallback: Hsla) -> Icon {
    if os_id.is_empty() {
        return Icon::new(gpui_kit::assets::IconName::Server).size(px(size)).text_color(fallback);
    }
    let data: &[u8] = match os_id {
        "fedora" => include_bytes!("../assets/os/fedora.svg"),
        "ubuntu" => include_bytes!("../assets/os/ubuntu.svg"),
        "debian" => include_bytes!("../assets/os/debian.svg"),
        "arch" | "archlinux" => include_bytes!("../assets/os/archlinux.svg"),
        "macos" | "darwin" | "apple" => include_bytes!("../assets/os/apple.svg"),
        "windows" => include_bytes!("../assets/os/windows.svg"),
        "rhel" | "redhat" => include_bytes!("../assets/os/redhat.svg"),
        "centos" => include_bytes!("../assets/os/centos.svg"),
        "rocky" | "rockylinux" => include_bytes!("../assets/os/rockylinux.svg"),
        "almalinux" | "alma" => include_bytes!("../assets/os/almalinux.svg"),
        "opensuse" | "opensuse-leap" | "opensuse-tumbleweed" | "sles" => include_bytes!("../assets/os/opensuse.svg"),
        "alpine" | "alpinelinux" => include_bytes!("../assets/os/alpinelinux.svg"),
        "nixos" => include_bytes!("../assets/os/nixos.svg"),
        "manjaro" => include_bytes!("../assets/os/manjaro.svg"),
        "linuxmint" | "mint" => include_bytes!("../assets/os/linuxmint.svg"),
        "pop" | "popos" => include_bytes!("../assets/os/popos.svg"),
        "gentoo" => include_bytes!("../assets/os/gentoo.svg"),
        "kali" | "kalilinux" => include_bytes!("../assets/os/kalilinux.svg"),
        "freebsd" => include_bytes!("../assets/os/freebsd.svg"),
        "elementary" => include_bytes!("../assets/os/elementary.svg"),
        "linux" => include_bytes!("../assets/os/linux.svg"),
        _ => return Icon::new(gpui_kit::assets::IconName::Server).size(px(size)).text_color(fallback),
    };
    Icon::default().data(data).size(px(size)).text_color(brand_color(os_id, fallback))
}

fn brand_color(os_id: &str, fallback: Hsla) -> Hsla {
    let hex = match os_id {
        "fedora" => 0x51a2da,
        "ubuntu" => 0xe95420,
        "debian" => 0xa81d33,
        "arch" | "archlinux" => 0x1793d1,
        "windows" => 0x0078d4,
        "rhel" | "redhat" => 0xee0000,
        "centos" => 0x262577,
        "rocky" | "rockylinux" => 0x10b981,
        "opensuse" | "opensuse-leap" | "opensuse-tumbleweed" | "sles" => 0x73ba25,
        "alpine" | "alpinelinux" => 0x0d597f,
        "nixos" => 0x5277c3,
        "manjaro" => 0x35bf5c,
        "linuxmint" | "mint" => 0x87cf3e,
        "pop" | "popos" => 0x48b9c7,
        "gentoo" => 0x54487a,
        "kali" | "kalilinux" => 0x557c94,
        "freebsd" => 0xab2b28,
        "elementary" => 0x64baff,
        "linux" => 0xfcc624,
        // Black marks disappear on a dark surface, and white marks disappear on a light one.
        "macos" | "darwin" | "apple" | "almalinux" | "alma" => return fallback,
        _ => return fallback,
    };
    Hsla::from(rgba((hex << 8) | 0xff))
}
