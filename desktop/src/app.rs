//! Offline EPUB reader, used when the web reader cannot start.

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    thread,
};

use eframe::egui::{
    self,
    emath::easing::cubic_out,
    epaint::text::{Fonts, Galley, LayoutJob, TextWrapping},
    pos2, vec2, Align, CentralPanel, Color32, Context, CornerRadius, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Id, Key, Label, Layout, Margin, Rect, Response, RichText,
    ScrollArea, Sense, SidePanel, Spinner, Stroke, StrokeKind, TextStyle, TopBottomPanel, Ui,
    UiBuilder, WidgetInfo, WidgetType,
};

use crate::epub::{self, Book, Chapter};

const MIN_FONT: f32 = 14.0;
const MAX_FONT: f32 = 36.0;
const READING_WIDTH: f32 = 720.0;
const LIBRARY_WIDTH: f32 = 760.0;
const CHAPTER_ROW: f32 = 36.0;
const BOOK_ROW: f32 = 70.0;
const BAR_HEIGHT: f32 = 40.0;

const PAPER: Color32 = Color32::from_rgb(0xf4, 0xef, 0xe7);
const SURFACE: Color32 = Color32::from_rgb(0xfb, 0xf8, 0xf2);
const INK: Color32 = Color32::from_rgb(0x24, 0x2b, 0x24);
const MUTED: Color32 = Color32::from_rgb(0x59, 0x63, 0x53);
const LINE: Color32 = Color32::from_rgb(0xd5, 0xd8, 0xc9);
const HIGHLIGHT: Color32 = Color32::from_rgb(0xe1, 0xe8, 0xd7);
const MOSS: Color32 = Color32::from_rgb(0x3e, 0x59, 0x3e);
const MOSS_HOVER: Color32 = Color32::from_rgb(0x4d, 0x6c, 0x4c);
const DANGER: Color32 = Color32::from_rgb(0x9b, 0x35, 0x28);
const CONTROL_RADIUS: CornerRadius = CornerRadius::same(8);

/// Seconds; matches the 180 ms control transition in DESIGN.md.
const MOTION: f32 = 0.18;
const MENU_HINT: &str =
    "Thư viện, nghe chương và các tính năng khác cần Reader chạy trên máy này. Hãy mở lại bằng mục 8 trong Reader menu.";

pub struct ReaderApp {
    /// Finished file picks; `None` means the picker was cancelled.
    sender: Sender<Picked>,
    receiver: Receiver<Picked>,
    local: Vec<Arc<Book>>,
    local_busy: bool,
    reading: Option<Reading>,
    last_read: Option<usize>,
    show_chapters: bool,
    error: Option<String>,
    font_size: f32,
    /// When the current view appeared, for its fade-in.
    shown_at: f64,
}

type Picked = Result<Option<Book>, String>;

struct Reading {
    book: Arc<Book>,
    current: usize,
    page: usize,
    content: Arc<Chapter>,
    /// Scroll offset to apply on the next frame.
    jump: Option<f32>,
    /// Scroll offset that keyboard scrolling is easing towards.
    glide: Option<f32>,
    fresh: bool,
    follow_list: bool,
    offset: f32,
    max_offset: f32,
    view_height: f32,
}

enum Action {
    OpenFile,
    OpenLocal(usize),
    Home,
    Go {
        chapter: usize,
        page: usize,
        follow: bool,
    },
    Font(f32),
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Primary,
    Quiet,
}

impl Reading {
    fn new(book: Arc<Book>) -> Self {
        Self {
            content: book.chapters[0].clone(),
            book,
            current: 0,
            page: 0,
            jump: Some(0.0),
            glide: None,
            fresh: true,
            follow_list: true,
            offset: 0.0,
            max_offset: 0.0,
            view_height: 0.0,
        }
    }

    fn set_content(&mut self, content: Arc<Chapter>) {
        self.page = self.page.min(content.pages.len() - 1);
        self.content = content;
        self.jump = Some(0.0);
        self.glide = None;
        self.fresh = true;
    }

    fn previous(&self) -> Option<Action> {
        let (chapter, page) = if self.page > 0 {
            (self.current, self.page - 1)
        } else {
            // Clamped to the last page by `set_content`.
            (self.current.checked_sub(1)?, usize::MAX)
        };
        Some(Action::Go {
            chapter,
            page,
            follow: true,
        })
    }

    fn next(&self) -> Option<Action> {
        let (chapter, page) = if self.page + 1 < self.content.pages.len() {
            (self.current, self.page + 1)
        } else if self.current + 1 < self.book.chapters.len() {
            (self.current + 1, 0)
        } else {
            return None;
        };
        Some(Action::Go {
            chapter,
            page,
            follow: true,
        })
    }

    /// Moves one frame closer to the keyboard scroll target.
    fn advance_glide(&mut self, ctx: &Context) {
        let Some(target) = self.glide else { return };
        if self.jump.is_some() {
            self.glide = None;
            return;
        }
        let (interrupted, elapsed) = ctx.input(|input| {
            (
                input.smooth_scroll_delta.y != 0.0 || input.pointer.any_down(),
                input.stable_dt.min(0.05),
            )
        });
        if interrupted {
            self.glide = None;
            return;
        }
        let target = target.clamp(0.0, self.max_offset);
        let distance = target - self.offset;
        if distance.abs() <= 1.0 || ctx.style().animation_time == 0.0 {
            self.jump = Some(target);
            self.glide = None;
        } else {
            let step = distance.abs() * (1.0 - (-18.0 * elapsed).exp());
            self.jump = Some(self.offset + distance.signum() * step.max(1.0));
            ctx.request_repaint();
        }
    }
}

impl ReaderApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure(&cc.egui_ctx);
        let (sender, receiver) = channel();
        Self {
            sender,
            receiver,
            local: Vec::new(),
            local_busy: false,
            reading: None,
            last_read: None,
            show_chapters: true,
            error: None,
            font_size: 20.0,
            shown_at: 0.0,
        }
    }

    fn handle(&mut self, ctx: &Context, picked: Picked) {
        self.local_busy = false;
        match picked {
            Ok(None) => {}
            Ok(Some(book)) => {
                self.local.push(Arc::new(book));
                self.open_local(ctx, self.local.len() - 1);
            }
            Err(message) => self.error = Some(message),
        }
    }

    fn apply(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::OpenFile => self.pick_file(ctx),
            Action::OpenLocal(index) => self.open_local(ctx, index),
            Action::Home => {
                self.reading = None;
                self.error = None;
                self.shown_at = ctx.input(|input| input.time);
            }
            Action::Go {
                chapter,
                page,
                follow,
            } => self.go(chapter, page, follow),
            Action::Font(delta) => {
                let size = (self.font_size + delta).clamp(MIN_FONT, MAX_FONT);
                if let Some(reading) = &mut self.reading {
                    // Text grows roughly in proportion, so stay near the same paragraph.
                    let ratio = size / self.font_size;
                    reading.jump = Some(reading.offset * ratio * ratio);
                }
                self.font_size = size;
            }
        }
    }

    fn pick_file(&mut self, ctx: &Context) {
        if self.local_busy {
            return;
        }
        self.local_busy = true;
        self.error = None;
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let picked = catch_unwind(AssertUnwindSafe(|| {
                rfd::FileDialog::new()
                    .set_title("Mở sách EPUB")
                    .add_filter("Sách EPUB", &["epub"])
                    .pick_file()
                    .map(|path| epub::open_file(&path))
                    .transpose()
            }))
            .unwrap_or_else(|_| Err("Không xử lý được tệp EPUB này.".into()));
            let _ = sender.send(picked);
            ctx.request_repaint();
        });
    }

    fn open_local(&mut self, ctx: &Context, index: usize) {
        let Some(book) = self.local.get(index).cloned() else {
            return;
        };
        self.last_read = Some(index);
        self.reading = Some(Reading::new(book));
        ctx.request_repaint();
    }

    fn go(&mut self, chapter: usize, page: usize, follow: bool) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        let Some(content) = reading.book.chapters.get(chapter).cloned() else {
            return;
        };
        reading.follow_list |= follow;
        reading.current = chapter;
        reading.page = page;
        reading.set_content(content);
    }

    fn shortcuts(&mut self, ctx: &Context) -> Option<Action> {
        // Space and arrows belong to the focused widget when there is one.
        let focused = ctx.memory(|memory| memory.focused().is_some());
        let reading = &mut self.reading;
        ctx.input(|input| {
            let pressed = |key| input.key_pressed(key);
            if input.modifiers.command {
                if pressed(Key::O) {
                    return Some(Action::OpenFile);
                }
                let reading = reading.as_ref()?;
                return if pressed(Key::ArrowLeft) {
                    reading.previous()
                } else if pressed(Key::ArrowRight) {
                    reading.next()
                } else if pressed(Key::Plus) || pressed(Key::Equals) {
                    Some(Action::Font(1.0))
                } else if pressed(Key::Minus) {
                    Some(Action::Font(-1.0))
                } else {
                    None
                };
            }
            let reading = reading.as_mut()?;
            if pressed(Key::Escape) {
                return Some(Action::Home);
            }
            let page = reading.view_height * 0.9;
            // Repeated presses add up even while the previous one is still easing.
            let from = reading.glide.unwrap_or(reading.offset);
            let target = if pressed(Key::Home) {
                0.0
            } else if pressed(Key::End) {
                reading.max_offset
            } else if pressed(Key::PageDown)
                || (!focused && pressed(Key::Space) && !input.modifiers.shift)
            {
                from + page
            } else if pressed(Key::PageUp) || (!focused && pressed(Key::Space)) {
                from - page
            } else if !focused && pressed(Key::ArrowDown) {
                from + 60.0
            } else if !focused && pressed(Key::ArrowUp) {
                from - 60.0
            } else {
                return None;
            };
            reading.glide = Some(target.clamp(0.0, reading.max_offset));
            None
        })
    }

    fn notice(&mut self, ctx: &Context) {
        let Some(error) = self.error.clone() else {
            return;
        };
        TopBottomPanel::top("notice")
            .frame(bar_frame(SURFACE))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(DANGER, error);
                    if button(ui, true, "Đóng", Tone::Quiet).clicked() {
                        self.error = None;
                    }
                });
            });
    }

    fn library(&mut self, ctx: &Context, action: &mut Option<Action>) {
        let opacity = fade(ctx, self.shown_at);
        CentralPanel::default()
            .frame(Frame::new().fill(PAPER))
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .id_salt("library")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        column(ui, LIBRARY_WIDTH, |ui| {
                            ui.set_opacity(opacity);
                            ui.add_space(36.0);
                            self.local_section(ui, action);
                            ui.add_space(40.0);
                        });
                    });
            });
    }

    fn local_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let rect = bar(ui, 48.0);
        side(ui, rect, "brand", false).label(
            RichText::new("Gác Sách")
                .size(36.0)
                .family(display())
                .color(INK),
        );
        let mut right = side(ui, rect, "open", true);
        if button(&mut right, !self.local_busy, "Mở EPUB…", Tone::Primary)
            .on_hover_text("Ctrl+O")
            .clicked()
        {
            *action = Some(Action::OpenFile);
        }
        ui.add_space(4.0);
        if self.local_busy {
            progress(ui, "Đang mở tệp EPUB…");
        } else {
            ui.colored_label(
                MUTED,
                "Đang ở chế độ offline. Mở một tệp EPUB để đọc ngay, không cần Internet.",
            );
        }
        ui.label(RichText::new(MENU_HINT).size(13.0).color(MUTED));
        if self.local.is_empty() {
            return;
        }

        ui.add_space(24.0);
        ui.label(section_title("Sách trên máy"));
        ui.add_space(4.0);
        for (index, book) in self.local.iter().enumerate() {
            let selected = self.last_read == Some(index);
            let detail = book_detail(&book.author, &format!("{} chương", book.chapters.len()));
            let state = if selected { "Vừa đọc" } else { "" };
            let id = Id::new(("local-book", index));
            if book_row(ui, id, true, selected, &book.title, &detail, state) {
                *action = Some(Action::OpenLocal(index));
            }
        }
    }

    fn reader_header(&mut self, ctx: &Context, action: &mut Option<Action>) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        TopBottomPanel::top("reader-header")
            .frame(bar_frame(PAPER))
            .show(ctx, |ui| {
                let rect = bar(ui, BAR_HEIGHT);

                let mut left = side(ui, rect, "left", false);
                if button(&mut left, true, "← Thư viện", Tone::Quiet)
                    .on_hover_text("Esc")
                    .clicked()
                {
                    *action = Some(Action::Home);
                }
                let (label, hint) = if self.show_chapters {
                    ("Ẩn mục lục", "Dành thêm chỗ cho trang đọc")
                } else {
                    ("Mục lục", "Hiện danh sách chương")
                };
                if button(&mut left, true, label, Tone::Quiet)
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.show_chapters = !self.show_chapters;
                    reading.follow_list = true;
                }

                let mut right = side(ui, rect, "right", true);
                if button(&mut right, !self.local_busy, "Mở EPUB…", Tone::Quiet)
                    .on_hover_text("Ctrl+O")
                    .clicked()
                {
                    *action = Some(Action::OpenFile);
                }
                if button(&mut right, self.font_size < MAX_FONT, "A+", Tone::Quiet)
                    .on_hover_text("Tăng cỡ chữ (Ctrl +)")
                    .clicked()
                {
                    *action = Some(Action::Font(1.0));
                }
                right.colored_label(MUTED, format!("{:.0}", self.font_size));
                if button(&mut right, self.font_size > MIN_FONT, "A−", Tone::Quiet)
                    .on_hover_text("Giảm cỡ chữ (Ctrl −)")
                    .clicked()
                {
                    *action = Some(Action::Font(-1.0));
                }

                let middle = Rect::from_min_max(
                    pos2(left.min_rect().right() + 12.0, rect.top()),
                    pos2(right.min_rect().left() - 12.0, rect.bottom()),
                );
                if middle.width() > 60.0 {
                    let title = RichText::new(reading.book.title.as_str())
                        .size(16.0)
                        .family(display())
                        .color(INK);
                    let hover = book_detail(&reading.book.title, &reading.book.author);
                    side(ui, middle, "book", false)
                        .put(middle, Label::new(title).truncate())
                        .on_hover_text(hover);
                }
            });
    }

    fn reader(&mut self, ctx: &Context, action: &mut Option<Action>) {
        let font_size = self.font_size;
        let Some(reading) = &mut self.reading else {
            return;
        };
        if std::mem::take(&mut reading.fresh) {
            self.shown_at = ctx.input(|input| input.time);
        }
        let opacity = fade(ctx, self.shown_at);
        reading.advance_glide(ctx);

        TopBottomPanel::bottom("navigation")
            .frame(bar_frame(PAPER))
            .show(ctx, |ui| {
                let rect = bar(ui, BAR_HEIGHT);
                let previous = reading.previous();
                let mut left = side(ui, rect, "previous", false);
                if button(&mut left, previous.is_some(), "← Trước", Tone::Quiet)
                    .on_hover_text("Ctrl+←")
                    .clicked()
                {
                    *action = previous;
                }
                let next = reading.next();
                let mut right = side(ui, rect, "next", true);
                if button(&mut right, next.is_some(), "Tiếp →", Tone::Primary)
                    .on_hover_text("Ctrl+→")
                    .clicked()
                {
                    *action = next;
                }

                let mut position = format!(
                    "Chương {}/{}",
                    reading.current + 1,
                    reading.book.chapters.len()
                );
                let pages = reading.content.pages.len();
                if pages > 1 {
                    position += &format!(" · Phần {}/{pages}", reading.page + 1);
                }
                let middle = rect.shrink2(vec2(130.0, 0.0));
                side(ui, middle, "position", false).put(
                    middle,
                    Label::new(RichText::new(position).color(MUTED)).truncate(),
                );
            });

        if self.show_chapters {
            // Leaves the text at least 60% of a narrow window.
            let widest = (ctx.screen_rect().width() * 0.4).clamp(200.0, 440.0);
            SidePanel::left("chapters")
                .default_width(272.0)
                .width_range(180.0..=widest)
                .frame(
                    Frame::new()
                        .fill(PAPER)
                        .inner_margin(Margin::symmetric(8, 12)),
                )
                .show(ctx, |ui| chapter_list(ui, reading, action));
        }

        CentralPanel::default()
            .frame(Frame::new().fill(SURFACE))
            .show(ctx, |ui| {
                let content = reading.content.clone();
                let mut area = ScrollArea::vertical()
                    .id_salt("text")
                    .auto_shrink([false, false]);
                if let Some(offset) = reading.jump.take() {
                    area = area.vertical_scroll_offset(offset);
                }
                let output = area.show(ui, |ui| {
                    column(ui, READING_WIDTH, |ui| {
                        ui.set_opacity(opacity);
                        ui.spacing_mut().item_spacing.y = font_size * 0.8;
                        ui.add_space(36.0);
                        if reading.page == 0 {
                            ui.label(
                                RichText::new(content.title.as_str())
                                    .size(font_size * 1.7)
                                    .line_height(Some(font_size * 2.1))
                                    .family(display())
                                    .color(INK),
                            );
                            ui.add_space(font_size * 0.5);
                        }
                        for block in &content.pages[reading.page] {
                            let text = RichText::new(block.text.as_str()).color(INK);
                            ui.label(if block.heading {
                                text.size(font_size * 1.25)
                                    .line_height(Some(font_size * 1.7))
                                    .family(display())
                            } else {
                                text.size(font_size).line_height(Some(font_size * 1.75))
                            });
                        }
                        ui.add_space(64.0);
                    });
                });
                reading.offset = output.state.offset.y;
                reading.view_height = output.inner_rect.height();
                reading.max_offset = (output.content_size.y - reading.view_height).max(0.0);

                // Position within the current page of text, along the top edge.
                if reading.max_offset > 0.0 {
                    let area = ui.max_rect();
                    let read = (reading.offset / reading.max_offset).clamp(0.0, 1.0);
                    let line = Rect::from_min_size(area.min, vec2(area.width() * read, 2.0));
                    ui.painter().rect_filled(line, CornerRadius::ZERO, MOSS);
                }
            });
    }
}

impl eframe::App for ReaderApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        while let Ok(picked) = self.receiver.try_recv() {
            self.handle(ctx, picked);
        }
        if let Some(action) = self.shortcuts(ctx) {
            self.apply(ctx, action);
        }
        let mut action = None;
        self.reader_header(ctx, &mut action);
        self.notice(ctx);
        if self.reading.is_some() {
            self.reader(ctx, &mut action);
        } else {
            self.library(ctx, &mut action);
        }
        if let Some(action) = action {
            self.apply(ctx, action);
            ctx.request_repaint();
        }
    }
}

fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

fn section_title(text: &str) -> RichText {
    RichText::new(text).size(20.0).family(display()).color(INK)
}

fn book_detail(first: &str, second: &str) -> String {
    match (first.is_empty(), second.is_empty()) {
        (true, _) => second.to_owned(),
        (_, true) => first.to_owned(),
        _ => format!("{first} · {second}"),
    }
}

/// Eased 0..1 state for hover, selection and disclosure.
fn motion(ui: &Ui, id: Id, on: bool) -> f32 {
    ui.ctx()
        .animate_bool_with_time_and_easing(id, on, ui.style().animation_time, cubic_out)
}

/// Opacity of a view that appeared at `since`.
fn fade(ctx: &Context, since: f64) -> f32 {
    let duration = ctx.style().animation_time;
    let elapsed = ctx.input(|input| input.time - since) as f32;
    if elapsed >= duration {
        return 1.0;
    }
    ctx.request_repaint();
    cubic_out((elapsed / duration).clamp(0.0, 1.0))
}

fn bar_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(16, 8))
}

/// Reserves a full-width strip whose contents are placed with [`side`].
fn bar(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

/// A row anchored to one edge of `rect` that never changes the parent's layout.
fn side(ui: &mut Ui, rect: Rect, salt: &str, from_right: bool) -> Ui {
    let layout = if from_right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect).layout(layout))
}

/// Centres content in a column that shrinks with the window.
fn column(ui: &mut Ui, max_width: f32, add_contents: impl FnOnce(&mut Ui)) {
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

fn progress(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        if ui.style().animation_time > 0.0 {
            ui.add(Spinner::new().size(14.0).color(MOSS));
        }
        ui.colored_label(MUTED, text);
    });
}

fn click_sense(enabled: bool) -> Sense {
    if enabled {
        Sense::click()
    } else {
        Sense::hover()
    }
}

fn button(ui: &mut Ui, enabled: bool, label: &str, tone: Tone) -> Response {
    let font = TextStyle::Button.resolve(ui.style());
    let (padding, height) = match tone {
        Tone::Primary => (18.0, 38.0),
        Tone::Quiet => (10.0, 34.0),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let size = vec2(galley.size().x + 2.0 * padding, height);
    let (rect, response) = ui.allocate_exact_size(size, click_sense(enabled));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));

    let hover = motion(
        ui,
        response.id.with("hover"),
        enabled && (response.hovered() || response.has_focus()),
    );
    let (mut fill, mut text) = match tone {
        Tone::Primary => (MOSS.lerp_to_gamma(MOSS_HOVER, hover), SURFACE),
        Tone::Quiet => (HIGHLIGHT.gamma_multiply(hover), INK),
    };
    if response.is_pointer_button_down_on() {
        fill = match tone {
            Tone::Primary => MOSS,
            Tone::Quiet => LINE,
        };
    }
    if !enabled {
        fill = fill.gamma_multiply(0.45);
        text = text.gamma_multiply(if tone == Tone::Primary { 0.9 } else { 0.45 });
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CONTROL_RADIUS, fill);
    painter.galley(rect.center() - galley.size() / 2.0, galley, text);
    focus_ring(ui, &response, rect);
    response
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CONTROL_RADIUS,
            Stroke::new(2.0_f32, MOSS),
            StrokeKind::Inside,
        );
    }
}

/// Shared look of book and chapter rows; the marker keeps selection from relying on tint alone.
fn row_background(ui: &Ui, response: &Response, rect: Rect, enabled: bool, selected: bool) {
    let hover = motion(
        ui,
        response.id.with("hover"),
        enabled && (response.hovered() || response.has_focus()),
    );
    let chosen = motion(ui, response.id.with("selected"), selected);
    ui.painter().rect_filled(
        rect,
        CONTROL_RADIUS,
        HIGHLIGHT.gamma_multiply((hover * 0.6).max(chosen)),
    );
    if chosen > 0.0 {
        let marker = Rect::from_center_size(
            pos2(rect.left() + 4.0, rect.center().y),
            vec2(3.0, rect.height() * 0.5 * chosen),
        );
        ui.painter()
            .rect_filled(marker, CornerRadius::same(2), MOSS);
    }
    focus_ring(ui, response, rect.shrink(1.0));
}

fn single_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.fonts(|fonts| fonts.layout_job(job))
}

fn book_row(
    ui: &mut Ui,
    id: Id,
    enabled: bool,
    selected: bool,
    title: &str,
    detail: &str,
    state: &str,
) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), BOOK_ROW));
    let response = ui.interact(rect, id, click_sense(enabled));
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            enabled,
            selected,
            format!("{title}, {detail}"),
        )
    });
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let clicked = response.clicked();
    if !ui.is_rect_visible(rect) {
        return clicked;
    }
    row_background(ui, &response, rect, enabled, selected);

    let inner = rect.shrink2(vec2(18.0, 0.0));
    let state = single_line(ui, state, FontId::proportional(13.0), MOSS, 100.0);
    let width = inner.width() - state.size().x - 16.0;
    let title_line = single_line(ui, title, FontId::new(18.0, display()), INK, width);
    let detail_line = single_line(ui, detail, FontId::proportional(13.5), MUTED, width);
    let shortened = title_line.elided;

    let gap = 4.0;
    let top = rect.center().y - (title_line.size().y + gap + detail_line.size().y) / 2.0;
    let detail_top = top + title_line.size().y + gap;
    let state_at = pos2(
        inner.right() - state.size().x,
        rect.center().y - state.size().y / 2.0,
    );
    let painter = ui.painter();
    painter.galley(pos2(inner.left(), top), title_line, INK);
    painter.galley(pos2(inner.left(), detail_top), detail_line, MUTED);
    painter.galley(state_at, state, MOSS);
    if shortened {
        response.on_hover_text(title);
    }
    clicked
}

fn chapter_list(ui: &mut Ui, reading: &mut Reading, action: &mut Option<Action>) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(section_title("Mục lục").size(17.0));
    });
    ui.add_space(6.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut area = ScrollArea::vertical()
        .id_salt("chapter-list")
        .auto_shrink([false, false]);
    if std::mem::take(&mut reading.follow_list) {
        let row = CHAPTER_ROW + ui.spacing().item_spacing.y;
        let offset = reading.current as f32 * row - ui.available_height() / 2.0;
        area = area.vertical_scroll_offset(offset.max(0.0));
    }
    area.show_rows(ui, CHAPTER_ROW, reading.book.chapters.len(), |ui, rows| {
        for index in rows {
            let title = reading.book.chapters[index].title.as_str();
            let selected = index == reading.current;
            let (_, rect) = ui.allocate_space(vec2(ui.available_width(), CHAPTER_ROW));
            let response = ui.interact(rect, Id::new(("chapter", index)), Sense::click());
            response
                .widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, title));
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
            row_background(ui, &response, rect, true, selected);
            let inner = rect.shrink2(vec2(14.0, 0.0));
            let color = if selected { MOSS } else { INK };
            let font = FontId::proportional(14.5);
            let line = single_line(ui, title, font, color, inner.width());
            let shortened = line.elided;
            let at = pos2(inner.left(), rect.center().y - line.size().y / 2.0);
            ui.painter().galley(at, line, color);
            if response.clicked() {
                *action = Some(Action::Go {
                    chapter: index,
                    page: 0,
                    follow: false,
                });
            }
            if shortened {
                response.on_hover_text(title);
            }
        }
    });
}

fn configure(ctx: &Context) {
    ctx.set_fonts(load_fonts());
    ctx.set_theme(egui::Theme::Light);
    // Ctrl +/- changes the reading font instead of scaling the whole window.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);

    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = PAPER;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, LINE);
    visuals.extreme_bg_color = SURFACE;
    visuals.faint_bg_color = HIGHLIGHT;
    visuals.error_fg_color = DANGER;
    visuals.hyperlink_color = MOSS;
    visuals.selection.bg_fill = Color32::from_rgb(0xc8, 0xd6, 0xba);
    visuals.selection.stroke = Stroke::new(1.5_f32, MOSS);
    let widgets = &mut visuals.widgets;
    for widget in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        widget.corner_radius = CONTROL_RADIUS;
        widget.bg_stroke = Stroke::new(1.0_f32, LINE);
        widget.fg_stroke = Stroke::new(1.0_f32, INK);
    }
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MOSS);
    widgets.active.bg_stroke = Stroke::new(1.0_f32, MOSS);

    let animation_time = if animations_enabled() { MOTION } else { 0.0 };
    ctx.all_styles_mut(|style| {
        for (text_style, size) in [
            (TextStyle::Body, 15.0),
            (TextStyle::Button, 15.0),
            (TextStyle::Small, 12.0),
            (TextStyle::Heading, 22.0),
        ] {
            style
                .text_styles
                .insert(text_style, FontId::proportional(size));
        }
        style.visuals = visuals.clone();
        style.animation_time = animation_time;
        style.spacing.item_spacing = vec2(8.0, 6.0);
    });
}

fn load_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let directory =
        PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    let load = |name: &str| {
        std::fs::read(directory.join(name))
            .ok()
            .map(FontData::from_owned)
    };

    // Prefer a Windows system font: egui's bundled font may lack some Vietnamese letters.
    if let Some(font) = ["segoeui.ttf", "arial.ttf", "tahoma.ttf"]
        .into_iter()
        .find_map(load)
    {
        fonts.font_data.insert("system".to_owned(), font.into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system".to_owned());
    }

    // The family must always exist, even when only the fallback fonts are available.
    let mut family = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    // Some Georgia versions lack Vietnamese letters, which would mix two typefaces in a word.
    // Palatino keeps its line gap below the text, so it needs a shift to look centred.
    if let Some(font) = [
        ("georgiab.ttf", 0.0),
        ("palab.ttf", 0.28),
        ("timesbd.ttf", 0.0),
    ]
    .into_iter()
    .filter_map(|(name, shift)| Some((load(name)?, shift)))
    .find(|(font, _)| covers_vietnamese(font))
    .map(|(mut font, shift)| {
        font.tweak.y_offset_factor = shift;
        font
    }) {
        fonts.font_data.insert("display".to_owned(), font.into());
        family.insert(0, "display".to_owned());
    }
    fonts.families.insert(display(), family);
    fonts
}

fn covers_vietnamese(font: &FontData) -> bool {
    const LETTERS: &str = "ảãạấầẩẫậắằẳẵặẻẽẹếềểễệỉĩịỏõọốồổỗộớờởỡợủũụứừửữựỳỷỹỵđĐƠƯẤẾỐỚỨ";
    let mut probe = FontDefinitions::empty();
    probe
        .font_data
        .insert("probe".to_owned(), font.clone().into());
    probe
        .families
        .insert(FontFamily::Proportional, vec!["probe".to_owned()]);
    Fonts::new(1.0, 2048, probe).has_glyphs(&FontId::proportional(16.0), LETTERS)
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
