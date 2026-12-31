//! Library, book, offline and account pages.

use std::{path::PathBuf, sync::Arc};

use eframe::egui::{
    pos2, vec2, Context, CornerRadius, FontId, Id, Key, Margin, Rect, Sense, Stroke, StrokeKind,
    TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
};

use crate::{
    app::{ReaderApp, View},
    atmosphere::contain,
    epub,
    panels::Panel,
    remote::{BookDetail, BookSummary},
    store::{valid_account, Progress, ADMIN},
    text::fold,
    theme::{
        bar, busy, button, choice, colors, column, display, error, focus_ring, icon_button,
        icon_text, motion, panel_frame, progress_bar, row, rows, search, side, single_line, subtle,
        title, Icon, Tone,
    },
};

const PAGE_WIDTH: f32 = 1060.0;
const CHAPTER_ROW: f32 = 44.0;
const COVER: Vec2 = vec2(150.0, 214.0);

#[derive(Default)]
pub struct Library {
    pub books: Arc<Vec<BookSummary>>,
    pub loaded: bool,
    pub loading: bool,
    /// Load once more when the running request ends.
    pub stale: bool,
    pub offline: bool,
    pub error: Option<String>,
    query: String,
    sort: Sort,
    uploads: Vec<Upload>,
    saved: Vec<(BookDetail, Vec<usize>)>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Recent,
    Title,
    Progress,
    Chapters,
}

const SORTS: [(Sort, &str); 4] = [
    (Sort::Recent, "Mới đọc"),
    (Sort::Title, "Tên sách"),
    (Sort::Progress, "Tiến độ"),
    (Sort::Chapters, "Số chương"),
];

struct Upload {
    path: PathBuf,
    stage: Stage,
}

#[derive(PartialEq)]
enum Stage {
    Waiting,
    Sending,
    Parsing,
    Done,
    Failed(String),
}

pub struct BookPage {
    pub id: String,
    pub detail: Option<Arc<BookDetail>>,
    error: Option<String>,
    /// Furthest chapter index and UTF-16 offset.
    pub progress: Option<(usize, usize)>,
    /// What to open as soon as the chapters are known.
    then: Option<Target>,
    query: String,
    fresh: bool,
}

#[derive(Clone, Copy)]
pub enum Target {
    Resume,
    Chapter(usize),
}

fn visible_books(books: &[BookSummary], query: &str, sort: Sort) -> Vec<usize> {
    let query = fold(query.trim());
    let mut shown: Vec<usize> = (0..books.len())
        .filter(|&index| {
            let book = &books[index];
            fold(&book.title).contains(&query) || fold(&book.author).contains(&query)
        })
        .collect();
    shown.sort_by(|&a, &b| {
        let (a, b) = (&books[a], &books[b]);
        match sort {
            Sort::Recent => b.last_read_at.cmp(&a.last_read_at),
            Sort::Title => fold(&a.title).cmp(&fold(&b.title)),
            Sort::Progress => b.progress_percent.total_cmp(&a.progress_percent),
            Sort::Chapters => b.chapter_count.cmp(&a.chapter_count),
        }
    });
    shown
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

impl ReaderApp {
    fn pick_uploads(&mut self, ctx: &Context) {
        self.run(
            ctx,
            || {
                Ok(rfd::FileDialog::new()
                    .set_title("Thêm sách vào thư viện")
                    .add_filter("Sách EPUB, PDF", &["epub", "pdf"])
                    .pick_files()
                    .unwrap_or_default())
            },
            |app, ctx, files| app.add_uploads(ctx, files.unwrap_or_default()),
        );
    }

    pub fn add_uploads(&mut self, ctx: &Context, files: Vec<PathBuf>) {
        if !self.signed_in() || files.is_empty() {
            return;
        }
        self.library
            .uploads
            .retain(|upload| upload.stage != Stage::Done);
        self.library
            .uploads
            .extend(files.into_iter().map(|path| Upload {
                path,
                stage: Stage::Waiting,
            }));
        self.next_upload(ctx);
    }

    /// One file at a time, so a long import never starves reading.
    fn next_upload(&mut self, ctx: &Context) {
        let uploads = &mut self.library.uploads;
        fn running(upload: &Upload) -> bool {
            matches!(upload.stage, Stage::Sending | Stage::Parsing)
        }
        if uploads.iter().any(running) {
            return;
        }
        let waiting = |upload: &Upload| upload.stage == Stage::Waiting;
        let (Some(index), Some(client)) = (uploads.iter().position(waiting), self.client.clone())
        else {
            return;
        };
        uploads[index].stage = Stage::Sending;
        let path = uploads[index].path.clone();
        let report = self.reporter(ctx);
        self.run(
            ctx,
            move || {
                client.upload(&path, move || {
                    report(Box::new(|app, _| {
                        for upload in &mut app.library.uploads {
                            if upload.stage == Stage::Sending {
                                upload.stage = Stage::Parsing;
                            }
                        }
                    }))
                })
            },
            |app, ctx, result| {
                if let Some(upload) = app
                    .library
                    .uploads
                    .iter_mut()
                    .find(|upload| running(upload))
                {
                    upload.stage = match result {
                        Ok(()) => Stage::Done,
                        Err(error) => Stage::Failed(error.message),
                    };
                }
                app.refresh_books(ctx);
                app.next_upload(ctx);
            },
        );
    }

    pub fn pick_local(&mut self, ctx: &Context) {
        self.run(
            ctx,
            || {
                let path = rfd::FileDialog::new()
                    .set_title("Mở sách EPUB trên máy")
                    .add_filter("Sách EPUB", &["epub"])
                    .pick_file();
                Ok(path.map(|path| epub::open_file(&path)).transpose()?)
            },
            |app, ctx, result| match result {
                Ok(Some(book)) => {
                    app.local.push(Arc::new(book));
                    app.read_local(ctx, app.local.len() - 1);
                }
                Ok(None) => {}
                Err(error) => app.fail(error.message),
            },
        );
    }

    fn delete_book(&mut self, ctx: &Context, book: &BookSummary) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let (id, name) = (book.id.clone(), book.title.clone());
        let mut books = (*self.library.books).clone();
        books.retain(|other| other.id != id);
        self.library.books = Arc::new(books);
        self.run(
            ctx,
            move || client.delete_book(&id).map(|()| id),
            move |app, ctx, result| match result {
                Ok(id) => {
                    app.store().cache().remove_book(&id);
                    app.tell(ctx, format!("Đã xóa “{name}”."), Some(id));
                }
                Err(error) => {
                    app.fail(error.message);
                    app.refresh_books(ctx);
                }
            },
        );
    }

    pub fn restore_book(&mut self, ctx: &Context, id: String) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.run(
            ctx,
            move || client.restore_book(&id),
            |app, ctx, result| {
                match result {
                    Ok(()) => app.tell(ctx, "Đã khôi phục sách.", None),
                    Err(error) => app.fail(error.message),
                }
                app.refresh_books(ctx);
            },
        );
    }

    pub fn open_book(&mut self, ctx: &Context, id: &str, then: Option<Target>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.book = Some(BookPage {
            id: id.into(),
            detail: None,
            error: None,
            progress: None,
            then,
            query: String::new(),
            fresh: true,
        });
        self.show(ctx, View::Book);
        let id = id.to_owned();
        let asked = id.clone();
        self.run(
            ctx,
            move || Ok((client.book(&id)?, client.progress(&id).unwrap_or_default())),
            move |app, ctx, result| {
                let waiting = app.store().state.progress.get(&asked).cloned();
                let Some(page) = app.book.as_mut().filter(|page| page.id == asked) else {
                    return;
                };
                let (detail, saved) = match result {
                    Ok(loaded) => loaded,
                    Err(error) => {
                        page.error = Some(error.message);
                        return;
                    }
                };
                let chapters = detail.chapters.as_deref().unwrap_or_default();
                let find = |id: &str| chapters.iter().position(|chapter| chapter.id == id);
                let saved = saved
                    .chapter_id
                    .and_then(|id| Some((find(&id)?, saved.character_position)));
                let waiting = waiting
                    .and_then(|next| Some((find(&next.chapter_id)?, next.character_position)));
                page.progress = saved.max(waiting);
                page.detail = Some(Arc::new(detail));
                match page.then.take() {
                    Some(Target::Resume) => {
                        let (chapter, at) = page.progress.unwrap_or_default();
                        app.read(ctx, chapter, at);
                    }
                    Some(Target::Chapter(chapter)) => app.read(ctx, chapter, 0),
                    None => {}
                }
            },
        );
    }

    /// Position to save for `chapter` of the open book.
    pub fn progress_at(detail: &BookDetail, chapter: usize, at: usize) -> Option<Progress> {
        let chapter = detail.chapters.as_ref()?.get(chapter)?;
        Some(Progress {
            chapter_id: chapter.id.clone(),
            chapter_number: chapter.chapter_number,
            character_position: at,
        })
    }

    pub fn library_view(&mut self, ctx: &Context) {
        self.page(ctx, "library", |app, ui| {
            column(ui, PAGE_WIDTH, |ui| {
                ui.add_space(28.0);
                app.library_header(ui);
                ui.add_space(20.0);
                app.library_status(ui);
                app.upload_list(ui);
                let books = app.library.books.clone();
                app.continue_card(ui, &books);
                app.local_books(ui);
                if !books.is_empty() {
                    app.shelf(ui, &books);
                }
                ui.add_space(48.0);
            });
        });
    }

    fn library_header(&mut self, ui: &mut Ui) {
        let rect = bar(ui, 48.0);
        side(ui, rect, "brand", false).label(title("Gác Sách", 34.0));
        if rect.width() > 840.0 {
            self.library_actions(&mut side(ui, rect, "actions", true));
        } else {
            ui.horizontal_wrapped(|ui| self.library_actions(ui));
        }
    }

    fn library_actions(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let ready = self.signed_in() && self.client.is_some();
        if icon_text(ui, ready, Icon::Upload, "Thêm sách", Tone::Primary)
            .on_hover_text("Chọn hoặc thả nhiều tệp EPUB, PDF")
            .clicked()
        {
            self.pick_uploads(&ctx);
        }
        if button(ui, true, "Mở EPUB trên máy", Tone::Outline)
            .on_hover_text("Đọc ngay, không thêm vào thư viện (Ctrl+O)")
            .clicked()
        {
            self.pick_local(&ctx);
        }
        let account = if self.signed_in() {
            &self.account
        } else {
            "Đăng nhập"
        };
        let account = format!("Tài khoản: {account}");
        if button(ui, true, &account, Tone::Quiet).clicked() {
            self.open_account_view(&ctx);
        }
        if button(ui, true, "Sách offline", Tone::Quiet).clicked() {
            self.library.saved = self
                .client
                .as_ref()
                .map(|client| client.saved_books())
                .unwrap_or_default();
            self.show(&ctx, View::Offline);
        }
        if icon_text(ui, true, Icon::Tune, "Giao diện", Tone::Quiet).clicked() {
            self.panel = Some(Panel::Look);
            self.panel_tab[1] = 1;
        }
    }

    fn library_status(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(message) = self.library.error.clone() {
            panel_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                error(ui, &message);
                let label = if self.library.loading {
                    "Đang kết nối…"
                } else {
                    "Thử lại"
                };
                if button(ui, !self.library.loading, label, Tone::Outline).clicked() {
                    self.connect(&ctx);
                }
            });
            ui.add_space(16.0);
        } else if self.library.offline {
            ui.label(subtle(
                "Đang ngoại tuyến. Bạn vẫn đọc được các chương đã lưu trên máy này.",
            ));
            ui.add_space(12.0);
        } else if self.library.loading && !self.library.loaded {
            busy(ui, "Đang mở thư viện…");
        } else if self.library.loaded && self.library.books.is_empty() {
            panel_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    ui.label(title("Kệ sách đang trống", 24.0));
                    ui.label(subtle(
                        "Kéo tệp EPUB hoặc PDF vào cửa sổ này, hoặc bấm “Thêm sách”.",
                    ));
                });
                ui.add_space(28.0);
            });
            ui.add_space(16.0);
        }
    }

    fn upload_list(&mut self, ui: &mut Ui) {
        if self.library.uploads.is_empty() {
            return;
        }
        let mut dismissed = None;
        panel_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (index, upload) in self.library.uploads.iter().enumerate() {
                let rect = bar(ui, 38.0);
                let (state, color) = match &upload.stage {
                    Stage::Waiting => ("Đang chờ".to_owned(), colors().muted),
                    Stage::Sending => ("Đang tải lên…".to_owned(), colors().accent),
                    Stage::Parsing => {
                        let text = "Đang xử lý tệp và tách chương…";
                        (text.to_owned(), colors().accent)
                    }
                    Stage::Done => ("Đã nhập".to_owned(), colors().accent),
                    Stage::Failed(reason) => {
                        (format!("Không nhập được: {reason}"), colors().danger)
                    }
                };
                let settled = matches!(upload.stage, Stage::Done | Stage::Failed(_));
                let mut right = side(ui, rect, "state", true);
                if settled
                    && icon_button(&mut right, true, Icon::Close, "Ẩn", Tone::Quiet).clicked()
                {
                    dismissed = Some(index);
                }
                let font = FontId::proportional(14.0);
                let line = single_line(&right, &state, font.clone(), color, rect.width() * 0.55);
                let size = line.size();
                let (area, response) = right.allocate_exact_size(size, Sense::hover());
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &state));
                right.painter().galley(area.min, line, color);
                let width = right.min_rect().left() - rect.left() - 12.0;
                let name = single_line(ui, &file_name(&upload.path), font, colors().ink, width);
                let at = pos2(rect.left(), rect.center().y - name.size().y / 2.0);
                ui.painter().galley(at, name, colors().ink);
            }
        });
        if let Some(index) = dismissed {
            self.library.uploads.remove(index);
        }
        ui.add_space(20.0);
    }

    fn continue_card(&mut self, ui: &mut Ui, books: &[BookSummary]) {
        let latest = books
            .iter()
            .filter(|book| book.last_read_at.is_some() && book.continue_chapter_id.is_some())
            .max_by_key(|book| &book.last_read_at);
        let Some(book) = latest else { return };
        let ctx = ui.ctx().clone();
        let mut read = false;
        panel_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(98.0, 140.0), Sense::hover());
                self.draw_cover(ui, rect, &book.id, &book.title, book.has_cover);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.label(subtle("Đang đọc dở"));
                    ui.label(title(&book.title, 24.0));
                    ui.label(book.continue_chapter_title.as_str());
                    ui.add_space(4.0);
                    let share = (book.progress_percent / 100.0) as f32;
                    let width = ui.available_width().min(420.0);
                    progress_bar(ui, width, share, "Đã đọc");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        read = icon_text(ui, true, Icon::Book, "Đọc tiếp", Tone::Primary).clicked();
                        ui.label(subtle(format!("{:.0}%", book.progress_percent)));
                    });
                });
            });
        });
        ui.add_space(24.0);
        if read {
            self.open_book(&ctx, &book.id, Some(Target::Resume));
        }
    }

    fn local_books(&mut self, ui: &mut Ui) {
        if self.local.is_empty() {
            return;
        }
        ui.label(title("Sách mở từ máy", 20.0));
        let local = self.local.clone();
        let opened = rows(ui, local.len(), 56.0, None, |ui, index, rect| {
            let book = &local[index];
            let count = format!("{} chương", book.chapters.len());
            let detail = match book.author.as_str() {
                "" => count,
                author => format!("{author} · {count}"),
            };
            let id = ui.id().with(("local", index));
            row(ui, id, rect, false, &book.title, &detail, "")
        });
        if let Some(index) = opened {
            self.read_local(&ui.ctx().clone(), index);
        }
        ui.add_space(24.0);
    }

    fn shelf(&mut self, ui: &mut Ui, books: &[BookSummary]) {
        let ctx = ui.ctx().clone();
        let rect = bar(ui, 44.0);
        let heading = format!("Kệ sách · {} cuốn", books.len());
        side(ui, rect, "shelf", false).label(title(&heading, 20.0));
        let mut right = side(ui, rect, "find", true);
        search(
            &mut right,
            &mut self.library.query,
            "Tìm tên sách, tác giả",
            230.0,
        );
        ui.horizontal_wrapped(|ui| {
            for (sort, label) in SORTS {
                if choice(ui, self.library.sort == sort, label).clicked() {
                    self.library.sort = sort;
                }
            }
        });
        ui.add_space(12.0);
        let shown = visible_books(books, &self.library.query, self.library.sort);
        if shown.is_empty() {
            ui.label(subtle("Không có sách nào khớp với từ khóa này."));
            return;
        }
        let gap = 22.0;
        let columns = (((ui.available_width() + gap) / (COVER.x + gap)) as usize).max(1);
        let cell = vec2(
            (ui.available_width() + gap) / columns as f32 - gap,
            COVER.y + 84.0,
        );
        let (mut opened, mut deleted) = (None, None);
        for line in shown.chunks(columns) {
            let rect = bar(ui, cell.y);
            for (index, &book) in line.iter().enumerate() {
                let min = rect.min + vec2((cell.x + gap) * index as f32, 0.0);
                let area = Rect::from_min_size(min, cell);
                match self.shelf_book(ui, area, &books[book]) {
                    Some(true) => deleted = Some(book),
                    Some(false) => opened = Some(book),
                    None => {}
                }
            }
            ui.add_space(gap - 6.0);
        }
        if let Some(book) = opened {
            self.open_book(&ctx, &books[book].id, None);
        } else if let Some(book) = deleted {
            self.delete_book(&ctx, &books[book]);
        }
    }

    /// `Some(true)` asks to delete the book, `Some(false)` to open it.
    fn shelf_book(&mut self, ui: &mut Ui, area: Rect, book: &BookSummary) -> Option<bool> {
        let palette = colors();
        let id = Id::new(("book", &book.id));
        let response = ui.interact(area, id, Sense::click());
        let detail = format!(
            "{} chương · {:.0}%",
            book.chapter_count, book.progress_percent
        );
        response.widget_info(|| {
            let label = format!("{}, {}, {detail}", book.title, book.author);
            WidgetInfo::labeled(WidgetType::Button, true, label)
        });
        let trash = Rect::from_min_size(area.right_top() + vec2(-44.0, 8.0), Vec2::splat(36.0));
        if !ui.is_rect_visible(area) {
            return None;
        }
        let active = response.contains_pointer() || response.has_focus();
        let hover = motion(ui, id.with("hover"), active);
        let slot = Rect::from_min_size(area.min, vec2(area.width(), COVER.y));
        let radius = CornerRadius::same(14);
        ui.painter().rect_filled(
            slot,
            radius,
            palette.soft.gamma_multiply(0.55 + 0.45 * hover),
        );
        let cover = slot.shrink(10.0).translate(vec2(0.0, -4.0 * hover));
        self.draw_cover(ui, cover, &book.id, &book.title, book.has_cover);

        let below = Rect::from_min_max(slot.left_bottom() + vec2(2.0, 6.0), area.max);
        let mut text = ui.new_child(UiBuilder::new().max_rect(below));
        text.spacing_mut().item_spacing.y = 3.0;
        let lines = [
            (&book.title, 15.0, palette.ink),
            (&book.author, 13.0, palette.muted),
            (&detail, 13.0, palette.muted),
        ];
        for (content, size, color) in lines {
            let font = FontId::proportional(size);
            let line = single_line(&text, content, font, color, below.width());
            let (rect, _) = text.allocate_exact_size(line.size(), Sense::hover());
            text.painter().galley(rect.min, line, color);
        }
        let share = (book.progress_percent / 100.0) as f32;
        progress_bar(&mut text, below.width(), share, "Đã đọc");
        focus_ring(ui, &response, area.expand(3.0));

        // Always present for keyboards and screen readers, but only shown when it is relevant.
        let mut corner = ui.new_child(UiBuilder::new().id_salt(id).max_rect(trash));
        let known = corner.data(|data| data.get_temp::<Id>(id));
        let focused = known.is_some() && corner.memory(|memory| memory.focused()) == known;
        corner.set_opacity(if focused { 1.0 } else { hover });
        corner
            .painter()
            .circle_filled(trash.center(), 18.0, palette.surface);
        let label = format!("Xóa {}", book.title);
        let delete = icon_button(&mut corner, true, Icon::Trash, &label, Tone::Outline);
        corner.data_mut(|data| data.insert_temp(id, delete.id));
        if delete.clicked() {
            return Some(true);
        }
        response.clicked().then_some(false)
    }

    /// The real cover, or a plain one with the title.
    pub fn draw_cover(&mut self, ui: &Ui, rect: Rect, id: &str, name: &str, has_cover: bool) {
        let cover = if has_cover {
            self.cover(ui.ctx(), id)
        } else {
            None
        };
        if let Some(cover) = cover {
            contain(ui.painter(), &cover, rect);
            return;
        }
        let palette = colors();
        let width = rect.width().min(rect.height() * 0.7);
        let book = Rect::from_center_size(rect.center(), vec2(width, rect.height()));
        let painter = ui.painter_at(book);
        let radius = CornerRadius::same(4);
        painter.rect_filled(book, radius, palette.surface);
        let spine = Rect::from_min_size(book.min, vec2(7.0, book.height()));
        painter.rect_filled(spine, CornerRadius::ZERO, palette.leaf);
        let line = Stroke::new(1.0_f32, palette.line);
        painter.rect_stroke(book, radius, line, StrokeKind::Inside);
        let font = FontId::new((width * 0.12).clamp(12.0, 18.0), display());
        let galley = painter.layout(name.to_owned(), font, palette.ink, width - 26.0);
        let at = pos2(book.left() + 17.0, book.top() + book.height() * 0.16);
        painter.galley(at, galley, palette.ink);
    }

    pub fn book_view(&mut self, ctx: &Context) {
        let Some(mut page) = self.book.take() else {
            self.show(ctx, View::Library);
            return;
        };
        let mut read = None;
        let mut back = ctx.input(|input| input.key_pressed(Key::Escape)) && self.panel.is_none();
        let mut again = false;
        self.page(ctx, "book", |app, ui| {
            column(ui, 860.0, |ui| {
                ui.add_space(24.0);
                back |= icon_text(ui, true, Icon::Back, "Thư viện", Tone::Quiet).clicked();
                ui.add_space(16.0);
                let Some(detail) = page.detail.clone() else {
                    match &page.error {
                        Some(message) => {
                            error(ui, message);
                            again = button(ui, true, "Thử lại", Tone::Primary).clicked();
                        }
                        None => busy(ui, "Đang mở sách…"),
                    }
                    return;
                };
                let chapters = detail.chapters.as_deref().unwrap_or_default();
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(168.0, 240.0), Sense::hover());
                    app.draw_cover(ui, rect, &detail.id, &detail.title, detail.has_cover);
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        ui.add_space(20.0);
                        ui.label(title(&detail.title, 32.0));
                        if !detail.author.is_empty() {
                            ui.label(detail.author.as_str());
                        }
                        ui.label(subtle(format!("{} chương", chapters.len())));
                        ui.add_space(14.0);
                        let label = match page.progress {
                            Some((chapter, _)) => format!("Đọc tiếp · Chương {}", chapter + 1),
                            None => "Bắt đầu đọc".to_owned(),
                        };
                        let ready = !chapters.is_empty();
                        if icon_text(ui, ready, Icon::Book, &label, Tone::Primary).clicked() {
                            read = Some(page.progress.unwrap_or_default());
                        }
                        if chapters.is_empty() {
                            ui.label(subtle("Sách này chưa có chương để đọc."));
                        }
                    });
                });
                ui.add_space(28.0);
                let rect = bar(ui, 44.0);
                side(ui, rect, "heading", false).label(title("Mục lục", 22.0));
                let mut right = side(ui, rect, "find", true);
                search(&mut right, &mut page.query, "Tìm chương", 230.0);
                ui.add_space(8.0);
                let current = page.progress.map(|progress| progress.0);
                let focus = std::mem::take(&mut page.fresh).then_some(current).flatten();
                // A long list starts at the top unless the reader is far into it.
                let focus = focus.filter(|&chapter| chapter > 8);
                let titles = chapters.iter().map(|chapter| chapter.title.as_str());
                let clicked =
                    chapter_rows(
                        ui,
                        titles,
                        &page.query,
                        current,
                        focus,
                        |index| match current {
                            Some(current) if index < current => "Đã đọc",
                            Some(current) if index == current => "Đang đọc",
                            _ => "Chưa đọc",
                        },
                    );
                if let Some(chapter) = clicked {
                    let saved = page.progress.filter(|progress| progress.0 == chapter);
                    read = Some(saved.unwrap_or((chapter, 0)));
                }
                ui.add_space(48.0);
            });
        });
        let id = page.id.clone();
        self.book = Some(page);
        if let Some((chapter, at)) = read {
            self.read(ctx, chapter, at);
        } else if again {
            self.open_book(ctx, &id, None);
        } else if back {
            self.show(ctx, View::Library);
            self.refresh_books(ctx);
        }
    }

    pub fn offline_view(&mut self, ctx: &Context) {
        let mut back = ctx.input(|input| input.key_pressed(Key::Escape)) && self.panel.is_none();
        let mut open = None;
        self.page(ctx, "offline", |app, ui| {
            column(ui, 760.0, |ui| {
                ui.add_space(24.0);
                back |= icon_text(ui, true, Icon::Back, "Thư viện", Tone::Quiet).clicked();
                ui.add_space(16.0);
                ui.label(title("Sách offline", 30.0));
                ui.label(subtle(
                    "Máy tự lưu 40 chương mở gần nhất của tài khoản này để đọc khi không có kết nối.",
                ));
                ui.add_space(16.0);
                if app.library.saved.is_empty() {
                    ui.label("Chưa có chương nào được lưu.");
                    return;
                }
                for (index, (book, saved)) in app.library.saved.iter().enumerate() {
                    ui.label(title(&book.title, 20.0));
                    let chapters = book.chapters.as_deref().unwrap_or_default();
                    let clicked = rows(ui, saved.len(), CHAPTER_ROW, None, |ui, line, rect| {
                        let name = &chapters[saved[line]].title;
                        let id = ui.id().with(("saved", index, line));
                        row(ui, id, rect, false, name, "", "")
                    });
                    if let Some(line) = clicked {
                        open = Some((book.id.clone(), saved[line]));
                    }
                    ui.add_space(16.0);
                }
                if button(ui, true, "Xóa toàn bộ chương đã lưu", Tone::Outline).clicked() {
                    app.store().cache().clear();
                    app.library.saved.clear();
                }
                ui.add_space(48.0);
            });
        });
        if let Some((book, chapter)) = open {
            self.open_book(ctx, &book, Some(Target::Chapter(chapter)));
        } else if back {
            self.show(ctx, View::Library);
        }
    }

    fn open_account_view(&mut self, ctx: &Context) {
        self.show(ctx, View::Account);
        if self.account == ADMIN {
            self.load_accounts(ctx);
        }
    }

    fn load_accounts(&mut self, ctx: &Context) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.run(
            ctx,
            move || client.accounts(),
            |app, _, result| match result {
                Ok(accounts) => app.sign_in.accounts = accounts,
                Err(error) => app.sign_in.error = Some(error.message),
            },
        );
    }

    pub fn account_view(&mut self, ctx: &Context) {
        let mut back = ctx.input(|input| input.key_pressed(Key::Escape)) && self.panel.is_none();
        let mut account = None;
        let mut submit = false;
        let signed_in = self.signed_in();
        let admin = self.account == ADMIN;
        self.page(ctx, "account", |app, ui| {
            column(ui, 560.0, |ui| {
                ui.add_space(24.0);
                if signed_in {
                    back |= icon_text(ui, true, Icon::Back, "Thư viện", Tone::Quiet).clicked();
                }
                ui.add_space(16.0);
                ui.label(title(
                    if signed_in {
                        "Tài khoản"
                    } else {
                        "Đăng nhập"
                    },
                    30.0,
                ));
                ui.add_space(12.0);
                if signed_in {
                    panel_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(title(&app.account, 20.0));
                        ui.label(subtle(if admin {
                            "Tài khoản chính của máy này."
                        } else {
                            "Tiến độ, dấu trang và tùy chỉnh được giữ riêng cho tài khoản này."
                        }));
                        ui.add_space(6.0);
                        if button(ui, true, "Đăng xuất", Tone::Outline).clicked() {
                            account = Some(String::new());
                        }
                    });
                    if !admin {
                        return;
                    }
                    ui.add_space(24.0);
                    ui.label(title("Người đọc khác", 20.0));
                    let others = app.sign_in.accounts.iter().filter(|name| *name != ADMIN);
                    let others: Vec<_> = others.map(String::as_str).collect();
                    ui.label(if others.is_empty() {
                        subtle("Chưa có tài khoản nào khác.")
                    } else {
                        subtle(others.join(", "))
                    });
                    ui.add_space(16.0);
                    ui.label(title("Tạo tài khoản", 20.0));
                }
                submit = app.credentials_form(ui, admin);
                if !signed_in {
                    ui.add_space(18.0);
                    let label = "Dùng tài khoản chính của máy này";
                    if button(ui, true, label, Tone::Outline).clicked() {
                        account = Some(ADMIN.to_owned());
                    }
                }
            });
        });
        if let Some(account) = account {
            self.open_account(ctx, &account);
        } else if submit {
            self.submit_credentials(ctx, admin);
        } else if back && signed_in {
            self.show(ctx, View::Library);
        }
    }

    fn credentials_form(&mut self, ui: &mut Ui, create: bool) -> bool {
        let form = &mut self.sign_in;
        let mut entered = false;
        for (label, value, secret) in [
            ("Tên tài khoản", &mut form.name, false),
            ("Mật khẩu", &mut form.password, true),
        ] {
            let label = ui.label(label);
            let field = TextEdit::singleline(value)
                .password(secret)
                .margin(Margin::symmetric(12, 9))
                .desired_width(f32::INFINITY);
            let response = ui.add_enabled(!form.busy, field).labelled_by(label.id);
            entered |= response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            ui.add_space(4.0);
        }
        if create {
            ui.label(subtle(
                "Tên 3–32 ký tự thường không dấu, số, “-” hoặc “_”. Mật khẩu ít nhất 10 ký tự.",
            ));
        }
        if let Some(message) = &form.error {
            error(ui, message);
        }
        if let Some(message) = &form.notice {
            ui.colored_label(colors().accent, message);
        }
        ui.add_space(6.0);
        let label = match (form.busy, create) {
            (true, _) => "Đang gửi…",
            (_, true) => "Tạo tài khoản",
            _ => "Đăng nhập",
        };
        let ready = !form.busy && !form.name.is_empty() && !form.password.is_empty();
        let clicked = button(ui, ready, label, Tone::Primary).clicked();
        ready && (clicked || entered)
    }

    fn submit_credentials(&mut self, ctx: &Context, create: bool) {
        let form = &mut self.sign_in;
        (form.error, form.notice) = (None, None);
        let name = form.name.trim().to_lowercase();
        if !valid_account(&name) {
            form.error = Some("Tên tài khoản không hợp lệ.".into());
            return;
        }
        if create && !(form.password.chars().count() >= 10 && form.password.len() <= 72) {
            form.error = Some("Mật khẩu cần ít nhất 10 ký tự và không quá 72 byte.".into());
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        form.busy = true;
        let password = std::mem::take(&mut form.password);
        self.run(
            ctx,
            move || {
                if create {
                    client.create_account(&name, &password).map(|()| name)
                } else {
                    client.sign_in(&name, &password)
                }
            },
            move |app, ctx, result| {
                app.sign_in.busy = false;
                match result {
                    Ok(name) if create => {
                        app.sign_in.name.clear();
                        app.sign_in.notice = Some(format!("Đã tạo tài khoản {name}."));
                        app.load_accounts(ctx);
                    }
                    // The name becomes a folder, so it is checked again.
                    Ok(name) if valid_account(&name) => app.open_account(ctx, &name),
                    Ok(_) => app.sign_in.error = Some("Tài khoản không hợp lệ.".into()),
                    Err(error) => app.sign_in.error = Some(error.message),
                }
            },
        );
    }
}

/// Chapter list with search, shared by the book page and the reader's contents panel.
pub fn chapter_rows<'a>(
    ui: &mut Ui,
    titles: impl Iterator<Item = &'a str>,
    query: &str,
    current: Option<usize>,
    focus: Option<usize>,
    state: impl Fn(usize) -> &'static str,
) -> Option<usize> {
    let titles: Vec<_> = titles.collect();
    let query = fold(query.trim());
    let shown: Vec<usize> = if query.is_empty() {
        (0..titles.len()).collect()
    } else {
        let matches = |&index: &usize| {
            fold(titles[index]).contains(&query) || (index + 1).to_string() == query
        };
        (0..titles.len()).filter(matches).collect()
    };
    if shown.is_empty() {
        ui.label(subtle("Không tìm thấy chương nào."));
    }
    let focus = focus.and_then(|chapter| shown.iter().position(|&index| index == chapter));
    rows(ui, shown.len(), CHAPTER_ROW, focus, |ui, line, rect| {
        let index = shown[line];
        let id = ui.id().with(("chapter", index));
        let selected = current == Some(index);
        row(ui, id, rect, selected, titles[index], "", state(index))
    })
    .map(|line| shown[line])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::Bench;

    #[test]
    fn searches_without_accents_and_sorts() {
        let books: Vec<BookSummary> = serde_json::from_str(
            r#"[{"id":"a","title":"Đấu Phá","author":"Thổ Đậu","chapterCount":9,"progressPercent":10},
                {"id":"b","title":"Ác mộng","chapterCount":3,"progressPercent":80,"lastReadAt":"2026-01-02T00:00:00Z"},
                {"id":"c","title":"Biển","chapterCount":5,"progressPercent":0,"lastReadAt":"2026-03-02T00:00:00Z"}]"#,
        )
        .unwrap();
        assert_eq!(visible_books(&books, "", Sort::Recent), [2, 1, 0]);
        assert_eq!(visible_books(&books, "", Sort::Title), [1, 2, 0]);
        assert_eq!(visible_books(&books, "", Sort::Progress), [1, 0, 2]);
        assert_eq!(visible_books(&books, "", Sort::Chapters), [0, 2, 1]);
        assert_eq!(visible_books(&books, " tho dau", Sort::Recent), [0]);
    }

    /// Both API tests count the books of one library.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Needs a running API with an empty throwaway database; see README.
    #[test]
    fn library_flow_against_a_real_api() {
        let Ok(endpoint) = std::env::var("READER_DESKTOP_TEST_API") else {
            return;
        };
        let _turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|lock| lock.into_inner());
        let token = std::env::var("READER_DESKTOP_TEST_TOKEN").ok();
        let mut bench = Bench::new("flow", &endpoint, token);
        let ctx = bench.ctx.clone();
        bench.wait("library loads", |app| app.library.loaded);
        let before = bench.app.library.books.len();

        std::fs::create_dir_all(&bench.folder.0).unwrap();
        let file = bench.folder.0.join("sách.epub");
        std::fs::write(&file, epub::tests::sample()).unwrap();
        let broken = bench.folder.0.join("hỏng.epub");
        std::fs::write(&broken, "không phải zip").unwrap();
        bench.app.add_uploads(&ctx, vec![broken, file]);
        bench.wait("both uploads finish", |app| {
            let uploads = &app.library.uploads;
            matches!(uploads[0].stage, Stage::Failed(_)) && uploads[1].stage == Stage::Done
        });
        bench.wait("the book appears", |app| {
            app.library.books.len() == before + 1
        });
        let books = bench.app.library.books.clone();
        let book = books
            .iter()
            .find(|book| book.title.contains("thử"))
            .unwrap();

        bench.app.open_book(&ctx, &book.id, Some(Target::Resume));
        bench.wait("the book opens", |app| app.reading.is_some());
        bench.frames(30);
        bench.press(Key::Space);
        bench.frames(180);
        let anchor = bench.app.reading.as_ref().unwrap().scroll().2;
        assert!(anchor > 0);
        bench.wait("progress is sent", |app| {
            app.store().state.progress.is_empty()
        });
        bench.press(Key::B);
        bench.wait("the bookmark is saved", |app| {
            app.reading.as_ref().unwrap().bookmarks.len() == 1
        });
        assert_eq!(
            bench.app.reading.as_ref().unwrap().bookmarks[0].character_position,
            anchor
        );
        bench.press(Key::Escape);
        bench.app.open_book(&ctx, &book.id, None);
        bench.wait("progress comes back", |app| {
            app.book.as_ref().unwrap().progress == Some((0, anchor))
        });

        // The chapter stays readable from the copy on this device.
        assert_eq!(bench.app.client.as_ref().unwrap().saved_books()[0].1, [0]);

        bench.app.delete_book(&ctx, book);
        bench.wait("undo is offered", |app| {
            app.toast.as_ref().is_some_and(|toast| toast.undo.is_some())
        });
        assert_eq!(bench.app.library.books.len(), before);
        bench.app.restore_book(&ctx, book.id.clone());
        bench.wait("the book is back", |app| {
            app.library.books.len() == before + 1
        });

        let name = format!("thu-{}", std::process::id());
        for create in [true, false] {
            if !create {
                bench.app.open_account(&ctx, "");
            }
            bench.app.sign_in.name = name.clone();
            bench.app.sign_in.password = "mật khẩu đủ dài".into();
            bench.app.submit_credentials(&ctx, create);
            bench.wait("the form is answered", |app| !app.sign_in.busy);
            assert_eq!(bench.app.sign_in.error, None);
        }
        assert_eq!(bench.app.account, name);
        bench.wait("the member's library loads", |app| app.library.loaded);
        // Books are shared, reading progress is not.
        let books = bench.app.library.books.clone();
        assert!(books.iter().all(|book| book.last_read_at.is_none()));
        bench.app.open_account(&ctx, ADMIN);
        bench.wait("the first account is back", |app| app.library.loaded);
        bench.app.delete_book(&ctx, book);
        bench.wait("cleaned up", |app| app.toast.is_some());
    }

    /// One page with a text layer.
    fn pdf() -> String {
        let text = "BT /F1 18 Tf 72 700 Td (Mua roi tren mai ngoi, gio lua qua khe cua.) Tj ET";
        let stream = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            &stream,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        ];
        let mut file = "%PDF-1.4\n".to_owned();
        let mut table = "0000000000 65535 f \n".to_owned();
        for (index, object) in objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", file.len());
            file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let start = file.len();
        file + &format!(
            "xref\n0 6\n{table}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
        )
    }

    /// Plays silently; needs a voice and an audio device besides the API.
    #[test]
    fn dropped_files_and_listening_against_a_real_api() {
        let Ok(endpoint) = std::env::var("READER_DESKTOP_TEST_API") else {
            return;
        };
        let _turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|lock| lock.into_inner());
        let token = std::env::var("READER_DESKTOP_TEST_TOKEN").ok();
        let mut bench = Bench::new("listen", &endpoint, token);
        let ctx = bench.ctx.clone();
        bench.wait("library and voices load", |app| {
            app.library.loaded && !app.voices.is_empty()
        });
        let known = bench.app.library.books.clone();

        std::fs::create_dir_all(&bench.folder.0).unwrap();
        let files = [
            ("nghe.epub", epub::tests::sample()),
            ("mưa.pdf", pdf().into_bytes()),
        ];
        let paths = files.map(|(name, content)| {
            let path = bench.folder.0.join(name);
            std::fs::write(&path, content).unwrap();
            path
        });
        bench.drop_files(paths.into());
        bench.wait("both files are imported", |app| {
            app.library.books.len() == known.len() + 2
        });
        let books = bench.app.library.books.clone();
        let added: Vec<_> = books
            .iter()
            .filter(|book| known.iter().all(|old| old.id != book.id))
            .collect();
        let (epub, pdf) = if added[0].title.contains("thử") {
            (added[0], added[1])
        } else {
            (added[1], added[0])
        };
        bench.app.open_book(&ctx, &pdf.id, Some(Target::Resume));
        bench.wait("the PDF opens", |app| {
            let content = app.reading.as_ref().and_then(|r| r.content.as_ref());
            content
                .is_some_and(|content| String::from_utf16_lossy(&content.text).contains("mai ngoi"))
        });
        bench.press(Key::Escape);

        let local = |voice: &&crate::remote::Voice| voice.provider == "vieneu";
        let voices: Vec<_> = bench.app.voices.iter().filter(local).collect();
        let ids = [0, 1].map(|index| voices.get(index).map(|voice| voice.id.clone()));
        let [narrator, other] = ids;
        bench.app.preferences.tts_voice_id = narrator;
        bench.app.preferences.tts_female_voice_id = other;
        bench.app.preferences.tts_dialogue = Some(true);
        bench.app.voicing.volume = 0.0;
        bench.app.open_book(&ctx, &epub.id, Some(Target::Resume));
        bench.wait("the book opens", |app| {
            app.reading.as_ref().is_some_and(|r| r.content.is_some())
        });
        bench.press(Key::End);
        bench.frames(120);
        let at = bench.app.reading.as_ref().unwrap().scroll().2;
        bench.app.listen_from(&ctx, at);
        bench.wait("the speaker is known", |app| {
            let listening = app.listening.as_ref().unwrap();
            listening.speakers() == ["Lâm Phong"] && !listening.status().loading
        });
        let before = bench.app.listening.as_ref().unwrap().position().unwrap();
        let cast = [("lâm phong".to_owned(), "female".to_owned())].into();
        bench.app.store().state.cast.insert(epub.id.clone(), cast);
        bench.wait("the new role is being made", |app| {
            app.listening.as_ref().unwrap().status().loading
        });
        bench.wait("listening continues", |app| {
            !app.listening.as_ref().unwrap().status().loading
        });
        let after = bench.app.listening.as_ref().unwrap().position().unwrap();
        assert!(
            after.0 == before.0 && after.1 >= before.1,
            "{before:?} {after:?}"
        );

        // Jump to the last passage, then let the voice reach the next chapter by itself.
        let last = bench.app.listening.as_ref().unwrap().status().count - 1;
        bench.app.listening.as_ref().unwrap().go(last);
        bench.wait("the voice opens the next chapter", |app| {
            let reading = app.reading.as_ref().unwrap();
            reading.current == 1 && reading.content.is_some()
        });
        assert!(bench.app.listening.is_some());
        bench.app.stop_listening();
        for book in added {
            bench.app.delete_book(&ctx, book);
        }
        bench.wait("cleaned up", |app| app.library.books.len() == known.len());
    }
}
