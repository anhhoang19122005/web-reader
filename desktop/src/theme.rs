//! Colours of the 21 web themes, fonts, and the widgets every view shares.

use std::{cell::Cell, path::PathBuf, sync::Arc};

use eframe::egui::{
    self,
    emath::easing::cubic_out,
    epaint::text::{Galley, LayoutJob, TextWrapping},
    pos2, vec2, Align, Area, Color32, ComboBox, Context, CornerRadius, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Id, Layout, Margin, Order, Painter, Pos2, Rect, Response, RichText,
    ScrollArea, Sense, Shape, Slider, Spinner, Stroke, StrokeKind, TextEdit, TextStyle, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType,
};

/// Seconds; matches the 180 ms control transition in DESIGN.md.
const MOTION: f32 = 0.18;
const PILL: CornerRadius = CornerRadius::same(255);
const PANEL: CornerRadius = CornerRadius::same(22);

/// Background, surface, ink, muted, line, accent, soft accent and leaf, from globals.css.
#[rustfmt::skip]
const THEMES: &[(&str, [u32; 8])] = &[
    ("light", [0xf5f7f3, 0xffffff, 0x222d24, 0x52624f, 0xd5dfd2, 0x365b40, 0xe0ebdd, 0x7b925b]),
    ("sepia", [0xf4efe7, 0xfbf8f2, 0x242b24, 0x596353, 0xd7d0c4, 0x475c28, 0xe5ead9, 0x7b925b]),
    ("dark", [0x151d18, 0x1d2921, 0xe5ebdf, 0xb4c2ae, 0x405244, 0xb4cf9a, 0x344836, 0x7b925b]),
    ("forest", [0x18251e, 0x23352a, 0xe4eedc, 0xb9cbb2, 0x49604c, 0xb1d099, 0x38533d, 0x96b279]),
    ("ocean", [0xedf4f7, 0xf7fbfd, 0x203640, 0x486470, 0xc4d9e1, 0x245f76, 0xd5e7ed, 0x79a7a5]),
    ("sakura", [0xfaf0f3, 0xfff8fa, 0x422b35, 0x725362, 0xe5cad5, 0x8f4564, 0xf1d8e2, 0xc0829a]),
    ("sunset", [0x292126, 0x362a30, 0xf4e7de, 0xd7bbae, 0x6b5055, 0xedb294, 0x593e43, 0xc58f68]),
    ("thanhlong", [0x0e1f1d, 0x17302d, 0xe3f5ef, 0xa9cbc3, 0x2f5650, 0x5fe0c0, 0x1f4a43, 0x4fd1b0]),
    ("bachho", [0xf1efe9, 0xfbfaf6, 0x23221f, 0x5d5a50, 0xcdc5ad, 0x7a5a0a, 0xece3c6, 0xc9a227]),
    ("chutuoc", [0x200f0d, 0x301915, 0xfbe9e1, 0xe0b9a9, 0x6a3328, 0xff7a45, 0x5a2a1f, 0xff8a4c]),
    ("huyenvu", [0x0b1220, 0x131c2e, 0xe5edf9, 0xa9b8d0, 0x2b3b57, 0x7db4ff, 0x1d2e4d, 0x6aa4e8]),
    ("hondon", [0x17121f, 0x221a2e, 0xece6f5, 0xbcb0cf, 0x4a3a63, 0xc39bff, 0x3a2a55, 0xa77df0]),
    ("cungky", [0x14161f, 0x1e2230, 0xeef0f7, 0xb6bbcf, 0x3d4560, 0xffd34d, 0x2f3550, 0xe6c14a]),
    ("daongot", [0x1b1a14, 0x28271d, 0xf0ede0, 0xc4c0a6, 0x54523b, 0xcdbb6e, 0x3d3b25, 0xa7a45a]),
    ("thaothiet", [0x1a1512, 0x271f1a, 0xf2e6dc, 0xccb9a8, 0x5d4a3a, 0x43c6a0, 0x1f3d34, 0xcd7f32]),
    ("rungsuong", [0x121a15, 0x18231c, 0xf6f9f3, 0xe2ebdf, 0x8fa892, 0xd4efbb, 0x3d5e43, 0x8fb27a]),
    ("hoguong", [0x0f1a24, 0x14212e, 0xf5f9fc, 0xe0e9f2, 0x8aa4bd, 0xcbe6fa, 0x2f4d66, 0x7ea5bd]),
    ("bienbinhminh", [0x1a130e, 0x21170f, 0xfff8f1, 0xf5e6d8, 0xc09a7a, 0xffe0c2, 0x5a3d26, 0xe0a46a]),
    ("cucquang", [0x0b1618, 0x0f1d1f, 0xf3fcf7, 0xdcefe5, 0x7fb3a0, 0xa8f5cc, 0x1f4a3c, 0x5fcf98]),
    ("nganha", [0x0a0d14, 0x0f131c, 0xf3f5fc, 0xdde1ef, 0x8590b3, 0xcdd6ff, 0x2b3452, 0x8a9bd6]),
    ("tinhvan", [0x0f0d16, 0x15121d, 0xfaf6fc, 0xe9e1ef, 0xa38fb3, 0xffd8bf, 0x4d3340, 0xe0875a]),
];

#[derive(Clone, Copy)]
pub struct Palette {
    pub paper: Color32,
    pub surface: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub soft: Color32,
    pub leaf: Color32,
    pub danger: Color32,
    pub dark: bool,
    /// The page shows a landscape photo, so text needs a dark halo.
    pub photo: bool,
}

const fn rgb(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn brightness(color: Color32) -> f32 {
    let [r, g, b, _] = color.to_array().map(f32::from);
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

pub fn is_photo(theme: &str) -> bool {
    const PHOTOS: [&str; 6] = [
        "rungsuong",
        "hoguong",
        "bienbinhminh",
        "cucquang",
        "nganha",
        "tinhvan",
    ];
    PHOTOS.contains(&theme)
}

pub fn palette(theme: &str) -> Palette {
    let (id, colors) = THEMES
        .iter()
        .find(|(id, _)| *id == theme)
        .unwrap_or(&THEMES[1]);
    let [paper, surface, ink, muted, line, accent, soft, leaf] = colors.map(rgb);
    let photo = is_photo(id);
    let dark = brightness(paper) < 0.5;
    Palette {
        paper,
        surface,
        ink,
        muted,
        line,
        accent,
        soft,
        leaf,
        danger: rgb(match (photo, dark) {
            (true, _) => 0xffd2cc,
            (_, true) => 0xffb7ae,
            _ => 0xa12a27,
        }),
        dark,
        photo,
    }
}

thread_local! {
    // Only the interface thread draws, and every widget needs the colours.
    static CURRENT: Cell<Palette> = Cell::new(palette("sepia"));
}

pub fn colors() -> Palette {
    CURRENT.get()
}

pub fn mix(a: Color32, b: Color32, share: f32) -> Color32 {
    a.lerp_to_gamma(b, share)
}

/// Fill of bars, cards and sheets.
pub fn chrome() -> Color32 {
    let palette = colors();
    mix(palette.surface, palette.accent, 0.05)
}

pub fn panel_frame() -> Frame {
    Frame::new()
        .fill(chrome())
        .stroke(Stroke::new(1.0_f32, colors().line))
        .corner_radius(PANEL)
        .inner_margin(Margin::symmetric(18, 14))
}

pub fn apply(ctx: &Context, theme: &str) {
    let palette = palette(theme);
    CURRENT.set(palette);
    let mut visuals = if palette.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = palette.paper;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.line);
    visuals.extreme_bg_color = palette.surface;
    visuals.faint_bg_color = palette.soft;
    visuals.error_fg_color = palette.danger;
    visuals.hyperlink_color = palette.accent;
    visuals.override_text_color = Some(palette.ink);
    visuals.selection.bg_fill = mix(palette.soft, palette.accent, 0.25);
    visuals.selection.stroke = Stroke::new(1.5_f32, palette.accent);
    visuals.slider_trailing_fill = true;
    let widgets = &mut visuals.widgets;
    for widget in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(12);
        widget.bg_stroke = Stroke::new(1.0_f32, palette.line);
        widget.fg_stroke = Stroke::new(1.5_f32, palette.ink);
        widget.bg_fill = palette.soft;
    }
    widgets.inactive.bg_fill = mix(palette.soft, palette.line, 0.6);
    widgets.inactive.weak_bg_fill = palette.surface;
    widgets.hovered.weak_bg_fill = palette.soft;
    widgets.active.weak_bg_fill = palette.soft;
    widgets.open.weak_bg_fill = palette.soft;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    ctx.set_theme(if palette.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.all_styles_mut(|style| style.visuals = visuals.clone());
}

pub fn setup(ctx: &Context) {
    ctx.set_fonts(load_fonts());
    // Ctrl +/- changes the reading font instead of scaling the whole window.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    let animation_time = if animations_enabled() { MOTION } else { 0.0 };
    ctx.all_styles_mut(|style| {
        for (text_style, size) in [
            (TextStyle::Body, 15.0),
            (TextStyle::Button, 15.0),
            (TextStyle::Small, 13.0),
            (TextStyle::Heading, 22.0),
        ] {
            style
                .text_styles
                .insert(text_style, FontId::proportional(size));
        }
        style.animation_time = animation_time;
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 7.0);
        style.spacing.interact_size.y = 34.0;
        style.spacing.combo_height = 320.0;
    });
}

/// The Windows "Animation effects" setting, read once at startup.
pub fn animated(ctx: &Context) -> bool {
    ctx.style().animation_time > 0.0
}

pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn han() -> FontFamily {
    FontFamily::Name("han".into())
}

/// Family of a reading font id from [`crate::prefs::FONTS`].
pub fn reading_font(id: &str) -> FontFamily {
    FontFamily::Name(format!("reading-{id}").into())
}

fn load_fonts() -> FontDefinitions {
    macro_rules! bundled {
        ($name:literal) => {
            FontData::from_static(include_bytes!(concat!("../assets/fonts/", $name, ".ttf")))
        };
    }
    let mut fonts = FontDefinitions::default();
    let directory =
        PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    let system = |name: &str| {
        std::fs::read(directory.join(name))
            .ok()
            .map(FontData::from_owned)
    };
    // egui's bundled font lacks some Vietnamese letters, so it is only a fallback for symbols.
    let interface = system("segoeui.ttf")
        .or_else(|| system("arial.ttf"))
        .unwrap_or_else(|| bundled!("be-vietnam-pro"));
    let mut fallback = fonts.families[&FontFamily::Proportional].clone();
    fallback.insert(0, "interface".to_owned());
    fonts
        .font_data
        .insert("interface".to_owned(), interface.into());
    fonts
        .families
        .insert(FontFamily::Proportional, fallback.clone());
    let sans = system("arial.ttf").unwrap_or_else(|| bundled!("be-vietnam-pro"));
    for (name, data) in [
        ("display", bundled!("source-serif-semibold")),
        ("han", bundled!("han")),
        ("reading-sans", sans),
        ("reading-serif", bundled!("source-serif")),
        ("reading-literata", bundled!("literata")),
        ("reading-merriweather", bundled!("merriweather")),
        ("reading-lora", bundled!("lora")),
        ("reading-noto-serif", bundled!("noto-serif")),
        ("reading-crimson-pro", bundled!("crimson-pro")),
        ("reading-be-vietnam-pro", bundled!("be-vietnam-pro")),
    ] {
        fonts.font_data.insert(name.to_owned(), data.into());
        let mut family = fallback.clone();
        family.insert(0, name.to_owned());
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    fonts
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Outline,
    Quiet,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Back,
    Next,
    List,
    Focus,
    Close,
    Play,
    Pause,
    Stop,
    Upload,
    Trash,
    Bookmark,
    Tune,
    Book,
}

/// Draws the icon in an 18-point box.
pub fn draw_icon(painter: &Painter, icon: Icon, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.7_f32, color);
    let at = |x: f32, y: f32| center + vec2(x, y);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(Shape::line(points, stroke));
    };
    match icon {
        Icon::Back => line(&[(3.0, -6.0), (-3.0, 0.0), (3.0, 6.0)]),
        Icon::Next => line(&[(-3.0, -6.0), (3.0, 0.0), (-3.0, 6.0)]),
        Icon::Close => {
            line(&[(-5.0, -5.0), (5.0, 5.0)]);
            line(&[(5.0, -5.0), (-5.0, 5.0)]);
        }
        Icon::List => {
            for y in [-5.0, 0.0, 5.0] {
                line(&[(-3.0, y), (7.0, y)]);
                painter.circle_filled(at(-6.5, y), 1.2, color);
            }
        }
        Icon::Focus => {
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(&[(x * 2.5, y * 6.5), (x * 6.5, y * 6.5), (x * 6.5, y * 2.5)]);
            }
        }
        Icon::Play => {
            let points = vec![at(-4.0, -6.0), at(6.0, 0.0), at(-4.0, 6.0)];
            painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Pause => {
            for x in [-3.5, 3.5] {
                let bar = Rect::from_center_size(at(x, 0.0), vec2(3.4, 12.0));
                painter.rect_filled(bar, CornerRadius::same(1), color);
            }
        }
        Icon::Stop => {
            let square = Rect::from_center_size(center, Vec2::splat(10.5));
            painter.rect_filled(square, CornerRadius::same(2), color);
        }
        Icon::Upload => {
            line(&[(0.0, 3.5), (0.0, -6.5)]);
            line(&[(-4.0, -2.5), (0.0, -6.5), (4.0, -2.5)]);
            line(&[(-7.0, 2.5), (-7.0, 6.5), (7.0, 6.5), (7.0, 2.5)]);
        }
        Icon::Trash => {
            line(&[(-6.0, -4.5), (6.0, -4.5)]);
            line(&[(-2.0, -4.5), (-2.0, -7.0), (2.0, -7.0), (2.0, -4.5)]);
            line(&[(-4.7, -4.5), (-4.0, 7.0), (4.0, 7.0), (4.7, -4.5)]);
        }
        Icon::Bookmark => line(&[
            (-4.5, -7.0),
            (4.5, -7.0),
            (4.5, 7.0),
            (0.0, 3.0),
            (-4.5, 7.0),
            (-4.5, -7.0),
        ]),
        Icon::Tune => {
            for (y, knob) in [(-4.5, 3.0), (4.5, -3.0)] {
                line(&[(-7.0, y), (7.0, y)]);
                painter.circle_filled(at(knob, y), 2.6, color);
            }
        }
        Icon::Book => {
            line(&[(0.0, -4.5), (0.0, 7.0)]);
            line(&[(0.0, -4.5), (-7.5, -6.0), (-7.5, 5.0), (0.0, 7.0)]);
            line(&[(0.0, -4.5), (7.5, -6.0), (7.5, 5.0), (0.0, 7.0)]);
        }
    }
}

pub fn button(ui: &mut Ui, enabled: bool, label: &str, tone: Tone) -> Response {
    pill(ui, enabled, None, label, true, tone, None)
}

pub fn icon_text(ui: &mut Ui, enabled: bool, icon: Icon, label: &str, tone: Tone) -> Response {
    pill(ui, enabled, Some(icon), label, true, tone, None)
}

/// The label is shown on hover and read by screen readers.
pub fn icon_button(ui: &mut Ui, enabled: bool, icon: Icon, label: &str, tone: Tone) -> Response {
    pill(ui, enabled, Some(icon), label, false, tone, None).on_hover_text(label)
}

/// A button that stays marked while `on`.
pub fn choice(ui: &mut Ui, on: bool, label: &str) -> Response {
    pill(ui, true, None, label, true, Tone::Outline, Some(on))
}

fn pill(
    ui: &mut Ui,
    enabled: bool,
    icon: Option<Icon>,
    label: &str,
    show_label: bool,
    tone: Tone,
    // Only for buttons that stay pressed.
    pressed: Option<bool>,
) -> Response {
    let palette = colors();
    let height = 36.0;
    let text = if show_label { label } else { "" };
    let font = TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let icon_width = match (icon, show_label) {
        (None, _) => 0.0,
        (_, true) => 24.0,
        (_, false) => 18.0,
    };
    let padding = if show_label { 14.0 } else { 9.0 };
    let size = vec2(galley.size().x + icon_width + 2.0 * padding, height);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let on = pressed == Some(true);
    response.widget_info(|| match pressed {
        Some(on) => WidgetInfo::selected(WidgetType::Button, enabled, on, label),
        None => WidgetInfo::labeled(WidgetType::Button, enabled, label),
    });

    let active = enabled && (response.hovered() || response.has_focus());
    let hover = motion(ui, response.id.with("hover"), active);
    let (mut fill, mut ink) = match tone {
        Tone::Primary => (
            mix(palette.accent, palette.ink, hover * 0.15),
            palette.paper,
        ),
        _ if on => (palette.soft, palette.accent),
        Tone::Outline => (mix(palette.surface, palette.soft, hover), palette.ink),
        Tone::Quiet => (palette.soft.gamma_multiply(hover), palette.ink),
    };
    if response.is_pointer_button_down_on() && tone != Tone::Primary {
        fill = palette.line;
    }
    if !enabled {
        fill = fill.gamma_multiply(0.5);
        ink = ink.gamma_multiply(0.5);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, PILL, fill);
    if tone == Tone::Outline {
        let border = if on { palette.accent } else { palette.line };
        painter.rect_stroke(rect, PILL, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    }
    if let Some(icon) = icon {
        let center = pos2(rect.left() + padding + 9.0, rect.center().y);
        draw_icon(painter, icon, center, ink);
    }
    let at = pos2(
        rect.left() + padding + icon_width,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(at, galley, ink);
    focus_ring(ui, &response, rect);
    response
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        let radius = CornerRadius::same((rect.height() / 2.0).min(20.0) as u8);
        let stroke = Stroke::new(2.0_f32, colors().accent);
        ui.painter()
            .rect_stroke(rect.expand(1.0), radius, stroke, StrokeKind::Outside);
    }
}

/// Eased 0..1 state for hover, selection and disclosure.
pub fn motion(ui: &Ui, id: Id, on: bool) -> f32 {
    ui.ctx()
        .animate_bool_with_time_and_easing(id, on, ui.style().animation_time, cubic_out)
}

pub fn title(text: &str, size: f32) -> RichText {
    RichText::new(text).size(size).family(display())
}

pub fn subtle(text: impl Into<String>) -> RichText {
    RichText::new(text).size(13.0).color(colors().muted)
}

pub fn error(ui: &mut Ui, text: &str) {
    ui.colored_label(colors().danger, text);
}

pub fn busy(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        if animated(ui.ctx()) {
            ui.add(Spinner::new().size(14.0).color(colors().accent));
        }
        ui.label(subtle(text));
    });
}

pub fn progress_bar(ui: &mut Ui, width: f32, share: f32, label: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::ProgressIndicator,
            true,
            format!("{label}: {:.0}%", share * 100.0),
        )
    });
    ui.painter().rect_filled(rect, PILL, colors().line);
    let mut done = rect;
    done.set_width(rect.width() * share.clamp(0.0, 1.0));
    ui.painter().rect_filled(done, PILL, colors().accent);
}

pub fn single_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.fonts(|fonts| fonts.layout_job(job))
}

/// Centres content in a column that shrinks with the window.
pub fn column(ui: &mut Ui, max_width: f32, add_contents: impl FnOnce(&mut Ui)) {
    let width = (ui.available_width() - 48.0).clamp(120.0, max_width);
    let margin = ((ui.available_width() - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(margin);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(width);
            add_contents(ui);
        });
    });
}

/// Reserves a full-width strip whose contents are placed with [`side`].
pub fn bar(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

/// A row anchored to one edge of `rect` that never changes the parent's layout.
pub fn side(ui: &mut Ui, rect: Rect, salt: &str, from_right: bool) -> Ui {
    let layout = if from_right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect).layout(layout))
}

pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32) {
    let response = ui.add(
        TextEdit::singleline(text)
            .hint_text(RichText::new(hint).color(colors().muted))
            .margin(Margin::symmetric(12, 9))
            .desired_width(width),
    );
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(hint));
}

/// Lists thousands of rows inside a scroll area but only draws those on screen.
/// Returns the clicked row; `focus` brings one into view.
pub fn rows(
    ui: &mut Ui,
    count: usize,
    height: f32,
    focus: Option<usize>,
    mut draw: impl FnMut(&mut Ui, usize, Rect) -> bool,
) -> Option<usize> {
    let rect = bar(ui, height * count as f32);
    let row = |index: usize| {
        let min = rect.min + vec2(0.0, height * index as f32);
        Rect::from_min_size(min, vec2(rect.width(), height))
    };
    if let Some(index) = focus {
        ui.scroll_to_rect(row(index), Some(Align::Center));
    }
    let visible = ui.clip_rect().intersect(rect);
    let first = ((visible.top() - rect.top()) / height).max(0.0) as usize;
    let last = ((visible.bottom() - rect.top()) / height).ceil().max(0.0) as usize;
    let mut clicked = None;
    for index in first..last.min(count) {
        if draw(ui, index, row(index)) {
            clicked = Some(index);
        }
    }
    clicked
}

/// A clickable row with a title, a detail line and a short state on the right.
pub fn row(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    selected: bool,
    text: &str,
    detail: &str,
    state: &str,
) -> bool {
    let palette = colors();
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        let label = [text, detail, state]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        WidgetInfo::labeled(WidgetType::Button, true, label)
    });
    let hover = motion(
        ui,
        id.with("hover"),
        response.hovered() || response.has_focus(),
    );
    let strength = if selected { 1.0 } else { hover * 0.7 };
    let area = rect.shrink2(vec2(0.0, 2.0));
    ui.painter().rect_filled(
        area,
        CornerRadius::same(12),
        palette.soft.gamma_multiply(strength),
    );
    let mut right = rect.right() - 12.0;
    if !state.is_empty() {
        let font = FontId::proportional(13.0);
        let color = if selected {
            palette.accent
        } else {
            palette.muted
        };
        let line = single_line(ui, state, font, color, rect.width() * 0.4);
        right -= line.size().x;
        let at = pos2(right, rect.center().y - line.size().y / 2.0);
        ui.painter().galley(at, line, color);
        right -= 12.0;
    }
    let left = rect.left() + 14.0;
    let color = if selected {
        palette.accent
    } else {
        palette.ink
    };
    let font = FontId::proportional(15.0);
    let line = single_line(ui, text, font, color, right - left);
    let font = FontId::proportional(13.0);
    let detail =
        (!detail.is_empty()).then(|| single_line(ui, detail, font, palette.muted, right - left));
    let total = line.size().y + detail.as_ref().map_or(0.0, |line| line.size().y + 2.0);
    let mut at = pos2(left, rect.center().y - total / 2.0);
    let height = line.size().y;
    ui.painter().galley(at, line, color);
    if let Some(detail) = detail {
        at.y += height + 2.0;
        ui.painter().galley(at, detail, palette.muted);
    }
    focus_ring(ui, &response, area.shrink(1.0));
    response.clicked()
}

/// Opacity of a view that appeared at `since`.
pub fn fade(ctx: &Context, since: f64) -> f32 {
    let duration = ctx.style().animation_time;
    let elapsed = ctx.input(|input| input.time - since) as f32;
    if elapsed >= duration {
        return 1.0;
    }
    ctx.request_repaint();
    cubic_out((elapsed / duration).clamp(0.0, 1.0))
}

/// A labelled drop-down; returns the newly chosen id. Options are id, name and group.
pub fn combo<'a>(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    current: &str,
    options: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Option<String> {
    let options: Vec<_> = options.collect();
    let shown = options
        .iter()
        .find(|option| option.0 == current)
        .map_or("—", |option| option.1);
    let mut chosen = None;
    ui.add_enabled_ui(enabled, |ui| {
        ui.vertical(|ui| {
            ui.label(label);
            let response = ComboBox::from_id_salt(label)
                .selected_text(shown)
                .width(ui.available_width())
                .truncate()
                .show_ui(ui, |ui| {
                    let mut group = "";
                    for (id, name, next) in &options {
                        if group != *next {
                            group = next;
                            ui.label(subtle(group));
                        }
                        if ui.selectable_label(*id == current, *name).clicked() {
                            chosen = Some((*id).to_owned());
                            // Keyboard and screen reader clicks do not close it by themselves.
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                    }
                })
                .response;
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::ComboBox, enabled, format!("{label}: {shown}"))
            });
        });
    });
    chosen
}

/// An on/off switch; true when it was just changed.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let palette = colors();
    let room = ui.available_width() - 52.0;
    let font = TextStyle::Body.resolve(ui.style());
    let text = ui
        .painter()
        .layout(label.to_owned(), font, palette.ink, room);
    let size = vec2(ui.available_width(), text.size().y.max(24.0) + 10.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, label));
    let slide = motion(ui, response.id.with("slide"), *on);
    let track = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(38.0, 22.0));
    let painter = ui.painter();
    painter.rect_filled(track, PILL, mix(palette.line, palette.accent, slide));
    let knob = pos2(track.left() + 11.0 + 16.0 * slide, track.center().y);
    painter.circle_filled(knob, 8.0, palette.surface);
    let at = pos2(rect.left() + 52.0, rect.center().y - text.size().y / 2.0);
    painter.galley(at, text, palette.ink);
    focus_ring(ui, &response, track.expand(2.0));
    response.clicked()
}

/// Slim sliders with an accent handle.
pub fn slider_style(ui: &mut Ui) {
    let palette = colors();
    ui.spacing_mut().interact_size.y = 20.0;
    let visuals = ui.visuals_mut();
    visuals.selection.bg_fill = palette.accent;
    let widgets = &mut visuals.widgets;
    widgets.inactive.bg_fill = palette.line;
    for widget in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        widget.fg_stroke = Stroke::new(2.0_f32, palette.accent);
    }
}

/// A labelled slider.
pub fn slider(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    shown: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
) {
    ui.add_enabled_ui(enabled, |ui| {
        let name = ui
            .horizontal(|ui| {
                let name = ui.label(label);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(subtle(shown))
                });
                name
            })
            .inner;
        slider_style(ui);
        ui.spacing_mut().slider_width = ui.available_width();
        ui.add(Slider::new(value, range).step_by(step).show_value(false))
            .labelled_by(name.id);
    });
}

pub fn tabs(ui: &mut Ui, selected: &mut usize, labels: &[String]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    let palette = colors();
    ui.painter().rect_filled(rect, PILL, palette.soft);
    let width = rect.width() / labels.len() as f32;
    let id = ui.id().with(&labels[0]);
    let slide = ui
        .ctx()
        .animate_value_with_time(id, *selected as f32, ui.style().animation_time);
    let tab = |index: f32| {
        let min = rect.min + vec2(width * index, 0.0);
        Rect::from_min_size(min, vec2(width, rect.height())).shrink(4.0)
    };
    ui.painter().rect_filled(tab(slide), PILL, palette.surface);
    for (index, label) in labels.iter().enumerate() {
        let area = tab(index as f32);
        let on = *selected == index;
        let response = ui.interact(area, id.with(index), Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, label));
        if response.clicked() {
            *selected = index;
        }
        let color = if on { palette.accent } else { palette.ink };
        let line = single_line(ui, label, FontId::proportional(15.0), color, area.width());
        ui.painter()
            .galley(area.center() - line.size() / 2.0, line, color);
        focus_ring(ui, &response, area);
    }
    ui.add_space(8.0);
}

/// A panel that slides in from the right over the page. Returns false once it should close.
pub fn sheet(
    ctx: &Context,
    id: &str,
    open: bool,
    heading: &str,
    detail: &str,
    add_contents: impl FnOnce(&mut Ui),
) -> bool {
    let id = Id::new(id);
    let time = ctx.style().animation_time * 1.3;
    let shown = ctx.animate_bool_with_time_and_easing(id, open, time, cubic_out);
    if shown == 0.0 {
        return open;
    }
    let mut keep = open;
    let screen = ctx.screen_rect();
    Area::new(id)
        // Above the effects of atmosphere.rs, which use the middle order.
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let backdrop = ui.interact(screen, id.with("backdrop"), Sense::click_and_drag());
            ui.painter()
                .rect_filled(screen, 0, Color32::from_black_alpha((shown * 60.0) as u8));
            let width = 440.0_f32.min(screen.width() - 24.0);
            let min = pos2(screen.right() - (width + 12.0) * shown, screen.top() + 12.0);
            let rect = Rect::from_min_size(min, vec2(width, screen.height() - 24.0));
            // Keeps clicks beside the controls from reaching the backdrop.
            ui.interact(rect, id.with("body"), Sense::click_and_drag());
            ui.painter().rect(
                rect,
                PANEL,
                chrome(),
                Stroke::new(1.0_f32, colors().line),
                StrokeKind::Inside,
            );
            let mut ui = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(20.0, 16.0))));
            ui.set_clip_rect(rect);
            let close = ui
                .horizontal(|ui| {
                    ui.label(title(heading, 22.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        icon_button(ui, true, Icon::Close, "Đóng", Tone::Quiet).clicked()
                    })
                    .inner
                })
                .inner;
            if !detail.is_empty() {
                ui.label(subtle(detail));
            }
            ui.add_space(8.0);
            ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink([false, false])
                .show(&mut ui, |ui| {
                    // Room for the scroll bar beside full-width controls.
                    ui.set_max_width(ui.available_width() - 12.0);
                    add_contents(ui);
                });
            let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape))
                && !ctx.memory(|memory| memory.any_popup_open());
            if backdrop.clicked() || close || escaped {
                keep = false;
            }
        });
    keep
}

/// Follows the Windows "Animation effects" accessibility setting.
#[cfg(windows)]
fn animations_enabled() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(
            action: u32,
            parameter: u32,
            value: *mut std::ffi::c_void,
            flags: u32,
        ) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut enabled: i32 = 1;
    // SAFETY: this query writes one BOOL (i32) to `value`, which outlives the call.
    let succeeded = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        )
    };
    succeeded == 0 || enabled != 0
}

#[cfg(not(windows))]
fn animations_enabled() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs;

    #[test]
    fn every_theme_has_its_own_readable_colours() {
        for (id, _) in prefs::THEMES {
            assert!(THEMES.iter().any(|theme| theme.0 == *id), "{id}");
            let palette = palette(id);
            let contrast = (brightness(palette.ink) - brightness(palette.paper)).abs();
            assert!(contrast > 0.5, "{id}: {contrast}");
        }
    }

    #[test]
    fn every_reading_font_covers_vietnamese() {
        const LETTERS: &str = "ảãạấầẩẫậắằẳẵặẻẽẹếềểễệỉĩịỏõọốồổỗộớờởỡợủũụứừửữựỳỷỹỵđĐƠƯẤẾỐỚỨ“”…–";
        let fonts = egui::epaint::text::Fonts::new(1.0, 2048, load_fonts());
        let families = prefs::FONTS.iter().map(|font| reading_font(font.0));
        for family in families.chain([display(), FontFamily::Proportional]) {
            let font = FontId::new(16.0, family);
            assert!(fonts.has_glyphs(&font, LETTERS), "{font:?}");
        }
    }
}
