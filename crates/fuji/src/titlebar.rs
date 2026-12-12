//! The window's own title bar, drawn in the app's colors, and on Linux the
//! window's frame.
//!
//! On Windows the system title bar is hidden and this replaces it. The bar
//! and its buttons are reported to Windows as the real caption and caption
//! buttons, so everything the system does with a title bar still works:
//! dragging, double-click to maximize, snapping, the snap layouts flyout on
//! the maximize button, and the system menu on right-click. The button
//! glyphs come from Windows' own icon font.
//!
//! On Linux Fuji asks to draw its own frame (GNOME doesn't draw one for
//! Wayland apps at all). Where the desktop agrees, the bar drags the
//! window, the frame has rounded corners, a shadow and edges to resize by,
//! and the buttons follow the desktop: GNOME's (and other GTK desktops')
//! order and side from `button-layout`, in Adwaita's style, or KDE's from
//! KWin's settings, in Breeze's. Where the desktop insists on drawing the
//! frame itself, it does, and the bar is a toolbar under it.
//!
//! Settings can hide the buttons on any system.

use std::sync::OnceLock;

use gpui::{
    AnyElement, App, Div, Hsla, ImageSource, Pixels, Resource, Stateful, Window, WindowControlArea,
    div, img, prelude::*, px, rgb,
};

use crate::{settings::Settings, theme};

pub const HEIGHT_PX: f32 = 52.;
pub const HEIGHT: Pixels = px(HEIGHT_PX);
const BUTTON_WIDTH: Pixels = px(46.);
/// The caption-button icons of Windows 11, and of Windows 10 as a fallback.
const ICON_FONT: &str = "Segoe Fluent Icons";
const ICON_FONT_FALLBACK: &str = "Segoe MDL2 Assets";

/// Whether Fuji draws the title bar on this system (on Linux, if the
/// desktop lets it: see [`draws_frame`]).
pub const CUSTOM: bool = cfg!(any(windows, target_os = "linux"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Style {
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Windows,
    /// GNOME and other GTK desktops: round, filled buttons.
    Adwaita,
    /// KDE: plain symbols, a circle on hover, red for close.
    Breeze,
}

/// Which buttons go on which side, and how they look.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub left: Vec<Button>,
    pub right: Vec<Button>,
    pub style: Style,
    /// The close button's hover fill.
    close_hover: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// This desktop's layout, read once.
pub fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(detect)
}

#[cfg(target_os = "linux")]
fn detect() -> Layout {
    linux::detect()
}

#[cfg(not(target_os = "linux"))]
fn detect() -> Layout {
    Layout {
        left: Vec::new(),
        right: vec![Button::Minimize, Button::Maximize, Button::Close],
        style: Style::Windows,
        // The red every Windows close button turns.
        close_hover: 0xc42b1c,
    }
}

/// Whether Fuji draws this window's frame and buttons (otherwise the
/// system does, or there's no title bar to draw).
pub fn draws_frame(window: &Window) -> bool {
    if cfg!(windows) {
        true
    } else if cfg!(target_os = "linux") {
        matches!(
            window.window_decorations(),
            gpui::Decorations::Client { .. }
        )
    } else {
        false
    }
}

/// The buttons for one side of the bar, if that side has any.
pub fn controls(side: Side, window: &Window, cx: &App) -> Option<Div> {
    if !draws_frame(window) || !Settings::get(cx).window_buttons {
        return None;
    }
    let layout = layout();
    let buttons = match side {
        Side::Left => &layout.left,
        Side::Right => &layout.right,
    };
    if buttons.is_empty() {
        return None;
    }
    let maximized = window.is_maximized();
    let row = div().flex().flex_none().items_center().h(HEIGHT);
    Some(match layout.style {
        Style::Windows => row.children(
            buttons
                .iter()
                .map(|&button| windows_button(button, maximized, layout.close_hover)),
        ),
        style => row
            .gap(px(if style == Style::Adwaita { 12. } else { 6. }))
            .map(|row| match side {
                Side::Left => row.pl(px(12.)).pr(px(4.)),
                Side::Right => row.pl(px(4.)).pr(px(12.)),
            })
            .children(
                buttons
                    .iter()
                    .map(|&button| drawn_button(style, button, maximized, layout.close_hover)),
            ),
    })
}

/// A stretch of the bar that drags the window (and maximizes on double-click).
pub fn drag_area() -> Div {
    let area = div()
        .h(HEIGHT)
        .flex()
        .items_center()
        .window_control_area(WindowControlArea::Drag);
    #[cfg(target_os = "linux")]
    let area = linux::draggable(area);
    area
}

/// The app's mark, for the left end of the bar.
pub fn brand() -> Div {
    div().flex().items_center().child(
        img(ImageSource::Resource(Resource::Embedded(
            "icon-96.png".into(),
        )))
        .size(px(30.))
        .rounded(px(7.))
        .flex_none(),
    )
}

/// The window's content in its frame: on Linux, when Fuji draws the frame,
/// rounded corners, a shadow and edges to resize the window by.
pub fn frame(content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
    #[cfg(target_os = "linux")]
    if draws_frame(window) {
        return linux::frame(content, window, cx);
    }
    // The bar's drag area runs to the window's top edge, which would make
    // it a place to move the window from, not resize it: a thin strip over
    // it hands that edge back to Windows for resizing.
    #[cfg(windows)]
    if !window.is_maximized() && !window.is_fullscreen() {
        return div()
            .relative()
            .size_full()
            .child(content)
            .child(
                div()
                    .id("resize-top")
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(4.))
                    .occlude(),
            )
            .into_any_element();
    }
    let _ = (window, cx);
    content.into_any_element()
}

/// The radius of the window's corners, for anything drawn up to them.
pub fn corner_radius(window: &Window) -> Pixels {
    #[cfg(target_os = "linux")]
    if draws_frame(window) {
        return linux::corner_radius(window);
    }
    let _ = window;
    px(0.)
}

fn windows_button(button: Button, maximized: bool, close_hover: u32) -> Stateful<Div> {
    let (id, glyph, area) = match button {
        Button::Minimize => ("window-minimize", "\u{e921}", WindowControlArea::Min),
        Button::Maximize => (
            "window-maximize",
            if maximized { "\u{e923}" } else { "\u{e922}" },
            WindowControlArea::Max,
        ),
        Button::Close => ("window-close", "\u{e8bb}", WindowControlArea::Close),
    };
    let (hover_fill, hover_ink): (Hsla, Hsla) = match button {
        Button::Close => (rgb(close_hover).into(), gpui::white()),
        _ => (theme::hover(), theme::text()),
    };
    div()
        .id(id)
        // Above the drag area: the pointer here is on a button, not the caption.
        .occlude()
        .w(BUTTON_WIDTH)
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(ICON_FONT)
        .font_fallbacks_named(ICON_FONT_FALLBACK)
        .text_size(px(10.))
        .text_color(theme::text_muted())
        .hover(move |el| el.bg(hover_fill).text_color(hover_ink))
        .window_control_area(area)
        .child(glyph)
}

/// A button Fuji draws and handles itself (Linux).
fn drawn_button(style: Style, button: Button, maximized: bool, close_hover: u32) -> Stateful<Div> {
    let (id, name, label) = match button {
        Button::Minimize => ("window-minimize", "minimize", "Minimize"),
        Button::Maximize if maximized => ("window-maximize", "restore", "Restore"),
        Button::Maximize => ("window-maximize", "maximize", "Maximize"),
        Button::Close => ("window-close", "close", "Close"),
    };
    let ink = theme::text();
    let base = div()
        .id(id)
        .occlude()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .tooltip(crate::ui::tooltip(label))
        .on_click(move |_, window, _| match button {
            Button::Minimize => window.minimize_window(),
            Button::Maximize => window.zoom_window(),
            Button::Close => window.remove_window(),
        });
    match style {
        Style::Adwaita => base
            .size(px(24.))
            .bg(ink.opacity(0.1))
            .hover(move |el| el.bg(ink.opacity(0.15)))
            .active(move |el| el.bg(ink.opacity(0.25)))
            .child(crate::assets::icon(&format!("adw-{name}"), px(16.), ink)),
        _ => {
            let close = button == Button::Close;
            let red: Hsla = rgb(close_hover).into();
            base.size(px(22.))
                .hover(move |el| {
                    if close {
                        el.bg(red)
                    } else {
                        el.bg(ink.opacity(0.15))
                    }
                })
                .active(move |el| {
                    if close {
                        el.bg(red.opacity(0.8))
                    } else {
                        el.bg(ink.opacity(0.25))
                    }
                })
                .group(id)
                .child(
                    crate::assets::icon(&format!("breeze-{name}"), px(18.), ink).group_hover(
                        id,
                        move |el| {
                            if close {
                                el.text_color(gpui::white())
                            } else {
                                el
                            }
                        },
                    ),
                )
        }
    }
}

/// The fallback-font call above, on anything styled.
trait FontFallback: Styled + Sized {
    fn font_fallbacks_named(mut self, family: &'static str) -> Self {
        self.text_style()
            .get_or_insert_with(Default::default)
            .font_fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![family.to_string()]));
        self
    }
}

impl<T: Styled> FontFallback for T {}

/// Reading the desktop's button layout. Kept apart from the drawing so the
/// parsing is tested everywhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod parse {
    use super::Button;

    /// GTK's `button-layout` / `gtk-decoration-layout`:
    /// `"appmenu:minimize,maximize,close"`, the left side before the colon.
    pub fn gtk(value: &str) -> (Vec<Button>, Vec<Button>) {
        let value = value.trim().trim_matches(|c| c == '\'' || c == '"');
        let (left, right) = value.split_once(':').unwrap_or(("", value));
        let side = |part: &str| {
            part.split(',')
                .filter_map(|name| match name.trim() {
                    "minimize" => Some(Button::Minimize),
                    "maximize" => Some(Button::Maximize),
                    "close" => Some(Button::Close),
                    _ => None,
                })
                .collect()
        };
        (side(left), side(right))
    }

    /// KWin's `ButtonsOnLeft` / `ButtonsOnRight`: a letter a button
    /// (I minimize, A maximize, X close; the rest Fuji doesn't have).
    pub fn kde(letters: &str) -> Vec<Button> {
        letters
            .chars()
            .filter_map(|c| match c {
                'I' => Some(Button::Minimize),
                'A' => Some(Button::Maximize),
                'X' => Some(Button::Close),
                _ => None,
            })
            .collect()
    }

    /// A key's value in an INI-style file (KDE's config files), from the
    /// given `[group]`.
    pub fn ini<'a>(text: &'a str, group: &str, key: &str) -> Option<&'a str> {
        let mut in_group = false;
        for line in text.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                in_group = name == group;
            } else if in_group
                && let Some((k, v)) = line.split_once('=')
                && k.trim() == key
            {
                return Some(v.trim());
            }
        }
        None
    }

    /// `"218,68,83"` as `0xda4453`.
    pub fn kde_color(value: &str) -> Option<u32> {
        let mut parts = value.split(',').map(|p| p.trim().parse::<u8>().ok());
        let (r, g, b) = (parts.next()??, parts.next()??, parts.next()??);
        Some(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use Button::*;

        #[test]
        fn gtk_layouts() {
            assert_eq!(gtk("'appmenu:close'"), (vec![], vec![Close]));
            assert_eq!(
                gtk("'close,minimize,maximize:'"),
                (vec![Close, Minimize, Maximize], vec![])
            );
            assert_eq!(
                gtk("menu:minimize,spacer,maximize,close"),
                (vec![], vec![Minimize, Maximize, Close])
            );
            assert_eq!(gtk("minimize,close"), (vec![], vec![Minimize, Close]));
            assert_eq!(gtk("close:minimize"), (vec![Close], vec![Minimize]));
        }

        #[test]
        fn kde_layouts() {
            assert_eq!(kde("MS"), vec![]);
            assert_eq!(kde("HIAX"), vec![Minimize, Maximize, Close]);
            assert_eq!(kde("XA"), vec![Close, Maximize]);
        }

        #[test]
        fn ini_values() {
            let text = "[Windows]\nButtonsOnLeft=X\n\n[org.kde.kdecoration2]\nButtonsOnLeft=XIA\nlibrary=org.kde.breeze\n";
            assert_eq!(
                ini(text, "org.kde.kdecoration2", "ButtonsOnLeft"),
                Some("XIA")
            );
            assert_eq!(ini(text, "org.kde.kdecoration2", "ButtonsOnRight"), None);
            assert_eq!(kde_color("218,68,83"), Some(0xda4453));
            assert_eq!(kde_color("218,68"), None);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicBool, Ordering},
    };

    use gpui::{
        AnyElement, App, Bounds, BoxShadow, CursorStyle, Decorations, Div, HitboxBehavior,
        MouseButton, Pixels, Point, ResizeEdge, Size, Tiling, Window, canvas, div, point,
        prelude::*, px,
    };

    use super::{Layout, Style, parse};
    use crate::theme;

    /// The see-through margin around the window, for its shadow and resize
    /// edges.
    const SHADOW: Pixels = px(12.);

    pub fn detect() -> Layout {
        let kde = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("KDE"));
        if kde {
            let kwinrc = read_config("kwinrc").unwrap_or_default();
            let group = "org.kde.kdecoration2";
            let left = parse::ini(&kwinrc, group, "ButtonsOnLeft").unwrap_or("MS");
            let right = parse::ini(&kwinrc, group, "ButtonsOnRight").unwrap_or("HIAX");
            // The color scheme's red, as Breeze's close button uses.
            let close_hover = read_config("kdeglobals")
                .and_then(|text| {
                    parse::ini(&text, "Colors:Window", "ForegroundNegative")
                        .and_then(parse::kde_color)
                })
                .unwrap_or(0xda4453);
            return Layout {
                left: parse::kde(left),
                right: parse::kde(right),
                style: Style::Breeze,
                close_hover,
            };
        }
        let value = gtk_layout().unwrap_or_else(|| "appmenu:close".into());
        let (left, right) = parse::gtk(&value);
        Layout {
            left,
            right,
            style: Style::Adwaita,
            close_hover: 0xc01c28,
        }
    }

    /// GNOME's `button-layout`: through the desktop portal (which also
    /// answers inside the Flatpak), then `gsettings`, then GTK's own file.
    fn gtk_layout() -> Option<String> {
        portal_setting("org.gnome.desktop.wm.preferences", "button-layout")
            .or_else(|| {
                let out = std::process::Command::new("gsettings")
                    .args(["get", "org.gnome.desktop.wm.preferences", "button-layout"])
                    .output()
                    .ok()?;
                out.status
                    .success()
                    .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
            })
            .or_else(|| {
                let text = read_config("gtk-3.0/settings.ini")?;
                parse::ini(&text, "Settings", "gtk-decoration-layout").map(str::to_string)
            })
            .filter(|value| !value.is_empty())
    }

    fn portal_setting(namespace: &str, key: &str) -> Option<String> {
        let connection = zbus::blocking::Connection::session().ok()?;
        let reply = connection
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "ReadOne",
                &(namespace, key),
            )
            .ok()?;
        // The value, or (from portals before `ReadOne`) a value in a value.
        let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
        match zbus::zvariant::Value::from(value) {
            zbus::zvariant::Value::Str(text) => Some(text.to_string()),
            zbus::zvariant::Value::Value(inner) => match *inner {
                zbus::zvariant::Value::Str(text) => Some(text.to_string()),
                _ => None,
            },
            _ => None,
        }
    }

    /// A file from the user's config folder. Inside the Flatpak that folder
    /// is the app's own, so the real one (which the manifest lets Fuji read
    /// these files from) is tried too.
    fn read_config(name: &str) -> Option<String> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
            dirs.push(dir.into());
        }
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".config"));
        }
        dirs.iter()
            .find_map(|dir| std::fs::read_to_string(dir.join(name)).ok())
    }

    /// The left button is down on the bar, and moving would drag.
    static PRESSED: AtomicBool = AtomicBool::new(false);

    /// Dragging the bar moves the window; double-click maximizes; the
    /// right button opens the window menu.
    pub fn draggable(area: Div) -> Div {
        area.on_mouse_down(MouseButton::Left, |event, window, _| {
            if !super::draws_frame(window) {
                return;
            }
            if event.click_count == 2 {
                PRESSED.store(false, Ordering::Relaxed);
                window.zoom_window();
            } else {
                PRESSED.store(true, Ordering::Relaxed);
            }
        })
        .on_mouse_up(MouseButton::Left, |_, _, _| {
            PRESSED.store(false, Ordering::Relaxed)
        })
        .on_mouse_move(|event, window, _| {
            if event.pressed_button == Some(MouseButton::Left)
                && PRESSED.swap(false, Ordering::Relaxed)
            {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            if super::draws_frame(window) {
                window.show_window_menu(event.position);
            }
        })
    }

    pub fn corner_radius(window: &Window) -> Pixels {
        match window.window_decorations() {
            Decorations::Client { tiling } if !tiling.is_tiled() => {
                if super::layout().style == Style::Breeze {
                    px(6.)
                } else {
                    px(12.)
                }
            }
            _ => px(0.),
        }
    }

    /// As Zed draws its frame: a see-through margin for the shadow, where
    /// the pointer resizes the window, around the rounded content.
    pub fn frame(content: impl IntoElement, window: &mut Window, _cx: &mut App) -> AnyElement {
        let Decorations::Client { tiling } = window.window_decorations() else {
            return content.into_any_element();
        };
        window.set_client_inset(SHADOW);
        let radius = corner_radius(window);
        let border = if theme::is_light() {
            gpui::black().opacity(0.18)
        } else {
            gpui::white().opacity(0.1)
        };
        div()
            .id("window-frame")
            .size_full()
            .when(!tiling.top, |el| el.pt(SHADOW))
            .when(!tiling.bottom, |el| el.pb(SHADOW))
            .when(!tiling.left, |el| el.pl(SHADOW))
            .when(!tiling.right, |el| el.pr(SHADOW))
            .on_mouse_down(MouseButton::Left, move |event, window, _| {
                let size = window.viewport_size();
                if let Some(edge) = resize_edge(event.position, SHADOW, size, tiling) {
                    window.start_window_resize(edge);
                }
            })
            .child(
                div()
                    .size_full()
                    .cursor(CursorStyle::Arrow)
                    .overflow_hidden()
                    .rounded(radius)
                    .when(!tiling.is_tiled(), |el| {
                        el.border_1().border_color(border).shadow(vec![BoxShadow {
                            color: gpui::black().opacity(0.35),
                            offset: point(px(0.), px(2.)),
                            blur_radius: SHADOW / 2.,
                            spread_radius: px(0.),
                        }])
                    })
                    .on_mouse_move(|_, _, cx| cx.stop_propagation())
                    .child(content),
            )
            .child(
                canvas(
                    |_, window, _| {
                        let bounds = Bounds::new(Point::default(), window.viewport_size());
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, hitbox, window, _| {
                        let size = window.viewport_size();
                        let Some(edge) = resize_edge(window.mouse_position(), SHADOW, size, tiling)
                        else {
                            return;
                        };
                        window.set_cursor_style(
                            match edge {
                                ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
                                ResizeEdge::Left | ResizeEdge::Right => {
                                    CursorStyle::ResizeLeftRight
                                }
                                ResizeEdge::TopLeft | ResizeEdge::BottomRight => {
                                    CursorStyle::ResizeUpLeftDownRight
                                }
                                ResizeEdge::TopRight | ResizeEdge::BottomLeft => {
                                    CursorStyle::ResizeUpRightDownLeft
                                }
                            },
                            &hitbox,
                        );
                    },
                )
                .size_full()
                .absolute()
                .top_0()
                .left_0(),
            )
            .into_any_element()
    }

    /// The edge or corner of the window under the pointer, if it's in the
    /// margin around the content.
    fn resize_edge(
        pos: Point<Pixels>,
        inset: Pixels,
        size: Size<Pixels>,
        tiling: Tiling,
    ) -> Option<ResizeEdge> {
        let content = Bounds::new(Point::default(), size).inset(inset * 1.5);
        if content.contains(&pos) {
            return None;
        }
        let corner = inset * 1.5;
        let (left, right) = (pos.x < corner, pos.x > size.width - corner);
        let (top, bottom) = (pos.y < corner, pos.y > size.height - corner);
        if top && left && !tiling.top && !tiling.left {
            return Some(ResizeEdge::TopLeft);
        }
        if top && right && !tiling.top && !tiling.right {
            return Some(ResizeEdge::TopRight);
        }
        if bottom && left && !tiling.bottom && !tiling.left {
            return Some(ResizeEdge::BottomLeft);
        }
        if bottom && right && !tiling.bottom && !tiling.right {
            return Some(ResizeEdge::BottomRight);
        }
        if !tiling.top && pos.y < inset {
            Some(ResizeEdge::Top)
        } else if !tiling.bottom && pos.y > size.height - inset {
            Some(ResizeEdge::Bottom)
        } else if !tiling.left && pos.x < inset {
            Some(ResizeEdge::Left)
        } else if !tiling.right && pos.x > size.width - inset {
            Some(ResizeEdge::Right)
        } else {
            None
        }
    }
}
