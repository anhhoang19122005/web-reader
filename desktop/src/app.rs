//! Application state, background jobs and the frame loop. The views live in their own modules.

use std::{
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    thread,
    time::Duration,
};

use eframe::egui::{
    vec2, Align2, Area, CentralPanel, Color32, Context, CornerRadius, FontId, Frame, Id, Key,
    LayerId, Margin, Order, Stroke, TextureHandle, TextureOptions, Ui, ViewportCommand,
};

use crate::{
    ambient::Ambient,
    atmosphere::{decode, Atmosphere},
    epub::Book,
    library::{BookPage, Library},
    panels::Panel,
    prefs::Preferences,
    reader::Reading,
    remote::{self, Client, Launch, RemoteError, Voice},
    store::{self, Progress, Store, ADMIN, GUEST},
    theme::{self, button, colors, display, icon_button, panel_frame, Icon, Tone},
    tts::Listening,
};

/// Same delay as the web reader.
const SAVE_DELAY: f64 = 0.5;
const RETRY_DELAY: f64 = 10.0;
/// The API keeps a deleted book for 30 seconds; stop offering in time.
const UNDO_SECONDS: f64 = 15.0;
const MAX_COVER_JOBS: usize = 4;

type Event = Box<dyn FnOnce(&mut ReaderApp, &Context) + Send>;

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Library,
    Book,
    Reader,
    Offline,
    Account,
}

pub struct Toast {
    text: String,
    error: bool,
    until: f64,
    /// Deleted book that can still be restored.
    pub undo: Option<String>,
}

/// Voice settings the web reader also forgets when it closes.
pub struct Voicing {
    pub rate: f64,
    pub pitch: f64,
    pub volume: f64,
    pub speed: f64,
}

pub struct ReaderApp {
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    /// Results of jobs started before the last account change are dropped.
    generation: u64,
    root: PathBuf,
    launch: Launch,
    launch_error: Option<String>,
    /// Empty while signed out.
    pub account: String,
    pub client: Option<Client>,
    pub store: Arc<Mutex<Store>>,
    pub saver: Option<Saver>,
    retry_at: Option<f64>,
    focused: bool,

    pub preferences: Preferences,
    /// `preferences` as last recorded for syncing.
    recorded: Preferences,
    save_at: Option<f64>,
    saving: bool,
    applied_theme: String,

    pub view: View,
    pub shown_at: f64,
    pub panel: Option<Panel>,
    pub panel_tab: [usize; 2],
    pub toast: Option<Toast>,
    pub atmosphere: Atmosphere,
    pub ambient: Option<Ambient>,
    covers: HashMap<String, Option<TextureHandle>>,
    cover_jobs: usize,

    pub library: Library,
    pub book: Option<BookPage>,
    pub local: Vec<Arc<Book>>,
    pub reading: Option<Reading>,
    /// Number of chapter requests so far.
    pub loads: u64,
    pub focus_mode: bool,
    pub voices: Vec<Voice>,
    pub voicing: Voicing,
    pub listening: Option<Listening>,
    pub listening_key: String,
    pub sign_in: SignIn,
}

#[derive(Default)]
pub struct SignIn {
    pub name: String,
    pub password: String,
    pub busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub accounts: Vec<String>,
}

/// Sends reading progress in the background; anything unsent waits on disk.
#[derive(Clone)]
pub struct Saver {
    store: Arc<Mutex<Store>>,
    wake: Sender<()>,
}

fn lock(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Saver {
    fn start(store: Arc<Mutex<Store>>, client: Client) -> Self {
        let (wake, woken) = channel::<()>();
        let queue = store.clone();
        thread::spawn(move || {
            while woken.recv().is_ok() {
                let waiting = lock(&queue).state.progress.clone();
                for (book, progress) in waiting {
                    match client.save_progress(&book, &progress) {
                        Err(error) if error.offline => break,
                        // A rejected position, such as one in a deleted book, never becomes valid.
                        _ => lock(&queue).confirm_progress(&book, &progress),
                    }
                }
            }
        });
        let _ = wake.send(());
        Self { store, wake }
    }

    pub fn queue(&self, book: &str, progress: Progress) {
        lock(&self.store).queue_progress(book, progress);
        let _ = self.wake.send(());
    }
}

impl ReaderApp {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Result<Launch, String>) -> Self {
        theme::setup(&cc.egui_ctx);
        let (launch, launch_error) = match launch {
            Ok(launch) => (launch, None),
            Err(message) => (Launch::default(), Some(message)),
        };
        Self::open(&cc.egui_ctx, launch, launch_error, store::root())
    }

    pub fn open(
        ctx: &Context,
        launch: Launch,
        launch_error: Option<String>,
        root: PathBuf,
    ) -> Self {
        let (sender, receiver) = channel();
        let account = store::last_account(&root);
        let mut app = Self {
            sender,
            receiver,
            generation: 0,
            store: Arc::new(Mutex::new(Store::open(&root, GUEST))),
            root,
            launch,
            launch_error,
            account: String::new(),
            client: None,
            saver: None,
            retry_at: None,
            focused: true,
            preferences: Preferences::default(),
            recorded: Preferences::default(),
            save_at: None,
            saving: false,
            applied_theme: String::new(),
            view: View::Library,
            shown_at: 0.0,
            panel: None,
            panel_tab: [0; 2],
            toast: None,
            atmosphere: Atmosphere::default(),
            ambient: None,
            covers: HashMap::new(),
            cover_jobs: 0,
            library: Library::default(),
            book: None,
            local: Vec::new(),
            reading: None,
            loads: 0,
            focus_mode: false,
            voices: Vec::new(),
            voicing: Voicing {
                rate: 0.95,
                pitch: 0.0,
                volume: 1.0,
                speed: 1.0,
            },
            listening: None,
            listening_key: String::new(),
            sign_in: SignIn::default(),
        };
        app.open_account(ctx, &account);
        app
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    /// Runs `job` on its own thread and `done` with its result on the interface thread.
    pub fn run<T: Send + 'static>(
        &self,
        ctx: &Context,
        job: impl FnOnce() -> Result<T, RemoteError> + Send + 'static,
        done: impl FnOnce(&mut Self, &Context, Result<T, RemoteError>) + Send + 'static,
    ) {
        let (sender, ctx, generation) = (self.sender.clone(), ctx.clone(), self.generation);
        thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(job))
                .unwrap_or_else(|_| Err("Không xử lý được dữ liệu này.".into()));
            let event = move |app: &mut Self, ctx: &Context| {
                if app.generation == generation {
                    done(app, ctx, result);
                }
            };
            let _ = sender.send(Box::new(event));
            ctx.request_repaint();
        });
    }

    /// Lets a running job report something before it finishes.
    pub fn reporter(&self, ctx: &Context) -> impl Fn(Event) + Send + 'static {
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        move |event| {
            let _ = sender.send(event);
            ctx.request_repaint();
        }
    }

    pub fn show(&mut self, ctx: &Context, view: View) {
        self.view = view;
        self.panel = None;
        self.shown_at = ctx.input(|input| input.time);
        if view != View::Reader {
            ctx.send_viewport_cmd(ViewportCommand::Title(crate::APP_NAME.into()));
        }
    }

    fn client_for(&self, account: &str) -> Result<Client, RemoteError> {
        let endpoint = match self.launch.endpoint() {
            Some(endpoint) => endpoint.clone(),
            None => remote::normalize_endpoint(remote::DEFAULT_ENDPOINT)?,
        };
        let folder = if account.is_empty() { GUEST } else { account };
        let account = if account.is_empty() { ADMIN } else { account };
        let cache = Store::open(&self.root, folder).cache();
        Client::new(endpoint, &self.launch, account, cache)
    }

    /// Switches to another account; an empty name signs out.
    pub fn open_account(&mut self, ctx: &Context, account: &str) {
        self.leave_reader();
        self.store().save();
        self.generation += 1;
        store::remember_account(&self.root, account);
        self.account = account.into();
        let folder = if account.is_empty() { GUEST } else { account };
        let store = Store::open(&self.root, folder);
        self.preferences = Preferences::default();
        self.preferences.merge(&store.state.preferences);
        self.preferences.merge(&store.state.pending);
        self.recorded = self.preferences.clone();
        self.store = Arc::new(Mutex::new(store));
        (self.save_at, self.saving, self.retry_at) = (None, false, None);
        (self.covers, self.cover_jobs) = (HashMap::new(), 0);
        self.library = Library::default();
        self.book = None;
        self.voices = Vec::new();
        self.sign_in = SignIn::default();
        self.saver = None;
        self.show(ctx, View::Library);
        match self.client_for(account) {
            Ok(client) => self.client = Some(client),
            Err(error) => {
                self.client = None;
                self.library.error = Some(error.message);
                return;
            }
        }
        if account.is_empty() {
            self.show(ctx, View::Account);
            return;
        }
        let client = self.client.clone();
        self.saver = client.map(|client| Saver::start(self.store.clone(), client));
        self.connect(ctx);
    }

    pub fn signed_in(&self) -> bool {
        !self.account.is_empty()
    }

    /// Loads everything the account needs, and sends whatever is still waiting.
    pub fn connect(&mut self, ctx: &Context) {
        if !self.signed_in() {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.retry_at = None;
        if self.voices.is_empty() {
            let client = client.clone();
            self.run(
                ctx,
                move || client.voices(),
                |app, _, result| app.voices = result.unwrap_or_default(),
            );
        }
        if self.store().state.pending.is_empty() {
            self.run(ctx, move || client.preferences(), Self::receive_preferences);
        } else {
            self.save_at = Some(0.0);
        }
        if let Some(saver) = &self.saver {
            let _ = saver.wake.send(());
        }
        self.refresh_books(ctx);
    }

    pub fn refresh_books(&mut self, ctx: &Context) {
        let Some(client) = self.client.clone().filter(|_| self.signed_in()) else {
            return;
        };
        if std::mem::replace(&mut self.library.loading, true) {
            // The running request may have started before the latest change.
            self.library.stale = true;
            return;
        }
        self.run(
            ctx,
            move || Ok((client.books()?, client.is_offline())),
            |app, ctx, result| {
                app.library.loading = false;
                let mut retry = true;
                match result {
                    Ok((books, offline)) => {
                        app.library.books = Arc::new(books);
                        app.library.loaded = true;
                        app.library.error = None;
                        app.library.offline = offline;
                        app.launch_error = None;
                        retry = offline;
                    }
                    Err(error) => {
                        let message = app.launch_error.clone().unwrap_or(error.message);
                        app.library.error = Some(message);
                    }
                }
                let now = ctx.input(|input| input.time);
                app.retry_at = retry.then_some(now + RETRY_DELAY);
                if std::mem::take(&mut app.library.stale) {
                    app.refresh_books(ctx);
                }
            },
        );
    }

    fn receive_preferences(
        &mut self,
        _: &Context,
        result: Result<Option<serde_json::Map<String, serde_json::Value>>, RemoteError>,
    ) {
        let mut store = lock(&self.store);
        match result {
            Ok(Some(values)) => {
                self.preferences.merge(&values);
                // Changes made while the request was running win.
                self.preferences.merge(&store.state.pending);
                self.recorded = self.preferences.clone();
                store.state.preferences = self.preferences.to_map();
                store.save();
            }
            Ok(None) => {
                store.state.pending = self.preferences.to_map();
                self.save_at = Some(0.0);
            }
            Err(_) => {}
        }
    }

    /// Records changes at once and sends them after a short pause, only the changed fields.
    fn sync_preferences(&mut self, ctx: &Context) {
        let now = ctx.input(|input| input.time);
        if self.preferences != self.recorded {
            let changes = self.preferences.changes(&self.recorded);
            self.recorded = self.preferences.clone();
            let mut store = lock(&self.store);
            store.state.preferences = self.preferences.to_map();
            store.state.pending.extend(changes);
            self.save_at = Some(now + SAVE_DELAY);
        }
        let Some(at) = self.save_at else { return };
        if now < at {
            ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            return;
        }
        self.save_at = None;
        self.store().save();
        let sent = self.store().state.pending.clone();
        let client = self.client.clone().filter(|_| self.signed_in());
        let Some(client) = client.filter(|_| !self.saving && !sent.is_empty()) else {
            return;
        };
        self.saving = true;
        let changes = sent.clone();
        self.run(
            ctx,
            move || client.save_preferences(&changes),
            move |app, ctx, result| {
                app.saving = false;
                let now = ctx.input(|input| input.time);
                if result.is_err_and(|error| error.offline) {
                    app.save_at = Some(now + RETRY_DELAY);
                    return;
                }
                let mut store = lock(&app.store);
                store
                    .state
                    .pending
                    .retain(|key, value| sent.get(key) != Some(value));
                store.save();
                if !store.state.pending.is_empty() {
                    app.save_at = Some(now);
                }
            },
        );
    }

    pub fn sync_status(&self) -> &'static str {
        if !self.signed_in() {
            "Đăng nhập để đồng bộ tùy chỉnh với tài khoản."
        } else if self.store().state.pending.is_empty() {
            "Đã đồng bộ với tài khoản."
        } else if self.library.offline || self.library.error.is_some() {
            "Đã lưu trên máy này, sẽ đồng bộ khi có kết nối."
        } else {
            "Đang lưu…"
        }
    }

    /// Cover of a book, once it has been downloaded.
    pub fn cover(&mut self, ctx: &Context, book: &str) -> Option<TextureHandle> {
        if let Some(cover) = self.covers.get(book) {
            return cover.clone();
        }
        let client = self.client.clone()?;
        if self.cover_jobs < MAX_COVER_JOBS {
            self.cover_jobs += 1;
            self.covers.insert(book.into(), None);
            let (id, name) = (book.to_owned(), format!("cover-{book}"));
            self.run(
                ctx,
                move || Ok(client.cover(&id).ok().and_then(|bytes| decode(&bytes, 480))),
                move |app, ctx, image| {
                    app.cover_jobs -= 1;
                    if let Ok(Some(image)) = image {
                        let texture = ctx.load_texture(&name, image, TextureOptions::LINEAR);
                        app.covers.insert(name[6..].into(), Some(texture));
                    }
                },
            );
        }
        None
    }

    pub fn tell(&mut self, ctx: &Context, text: impl Into<String>, undo: Option<String>) {
        let now = ctx.input(|input| input.time);
        self.toast = Some(Toast {
            text: text.into(),
            error: false,
            until: now + if undo.is_some() { UNDO_SECONDS } else { 4.0 },
            undo,
        });
    }

    /// Errors stay until they are closed.
    pub fn fail(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            error: true,
            until: f64::INFINITY,
            undo: None,
        });
    }

    fn toast(&mut self, ctx: &Context) {
        let now = ctx.input(|input| input.time);
        if self.toast.as_ref().is_some_and(|toast| now >= toast.until) {
            self.toast = None;
        }
        let Some(toast) = &self.toast else { return };
        if toast.until.is_finite() {
            ctx.request_repaint_after(Duration::from_secs_f64(toast.until - now));
        }
        let (mut close, mut undo) = (false, None);
        let above = if self.view == View::Reader {
            -110.0
        } else {
            -24.0
        };
        Area::new(Id::new("toast"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, above))
            .show(ctx, |ui| {
                panel_frame().show(ui, |ui| {
                    ui.set_max_width(520.0);
                    let color = if toast.error {
                        colors().danger
                    } else {
                        colors().ink
                    };
                    let actions = if toast.undo.is_some() { 150.0 } else { 50.0 };
                    ui.horizontal(|ui| {
                        ui.scope(|ui| {
                            ui.set_max_width(520.0 - actions);
                            ui.colored_label(color, &toast.text);
                        });
                        if let Some(book) = &toast.undo {
                            if button(ui, true, "Hoàn tác", Tone::Primary).clicked() {
                                undo = Some(book.clone());
                            }
                        }
                        close = icon_button(ui, true, Icon::Close, "Đóng", Tone::Quiet).clicked();
                    });
                });
            });
        if let Some(book) = undo {
            self.toast = None;
            self.restore_book(ctx, book);
        } else if close {
            self.toast = None;
        }
    }

    fn update_ambient(&mut self) {
        let audible = self.view == View::Reader;
        let speaking = self
            .listening
            .as_ref()
            .is_some_and(|listening| !listening.status().paused);
        let preferences = &self.preferences;
        if let Some(ambient) = &mut self.ambient {
            let volume = if audible {
                preferences.ambient_volume
            } else {
                0.0
            };
            ambient.update(&preferences.sound, volume, speaking);
        }
    }

    fn handle_files(&mut self, ctx: &Context) {
        let (hovering, dropped) = ctx.input(|input| {
            let dropped = input.raw.dropped_files.iter();
            (
                !input.raw.hovered_files.is_empty(),
                dropped
                    .filter_map(|file| file.path.clone())
                    .collect::<Vec<_>>(),
            )
        });
        if !dropped.is_empty() {
            self.add_uploads(ctx, dropped);
        }
        if hovering && self.signed_in() {
            let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("drop")));
            let screen = ctx.screen_rect();
            painter.rect_filled(screen, 0, colors().paper.gamma_multiply(0.92));
            let stroke = Stroke::new(2.0_f32, colors().accent);
            let area = screen.shrink(24.0);
            let radius = CornerRadius::same(22);
            painter.rect_stroke(area, radius, stroke, eframe::egui::StrokeKind::Inside);
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Thả tệp EPUB hoặc PDF để thêm vào thư viện",
                FontId::new(24.0, display()),
                colors().ink,
            );
        }
    }

    /// A page without its own panels: one scrolling column on the shared background.
    pub fn page(&mut self, ctx: &Context, id: &str, add_contents: impl FnOnce(&mut Self, &mut Ui)) {
        let opacity = theme::fade(ctx, self.shown_at);
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                eframe::egui::ScrollArea::vertical()
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| add_contents(self, ui));
            });
    }

    pub fn frame(&mut self, ctx: &Context) {
        while let Ok(event) = self.receiver.try_recv() {
            event(self, ctx);
        }
        if self.applied_theme != self.preferences.theme {
            self.applied_theme.clone_from(&self.preferences.theme);
            theme::apply(ctx, &self.applied_theme);
        }
        let (now, focused) = ctx.input(|input| (input.time, input.focused));
        let returned = focused && !std::mem::replace(&mut self.focused, focused);
        let retry = self.retry_at.is_some_and(|at| now >= at);
        if returned || retry {
            self.connect(ctx);
        } else if let Some(at) = self.retry_at {
            ctx.request_repaint_after(Duration::from_secs_f64(at - now));
        }
        self.handle_files(ctx);
        if ctx.input(|input| input.modifiers.command && input.key_pressed(Key::O)) {
            self.pick_local(ctx);
        }

        let reading = self.view == View::Reader;
        self.atmosphere
            .background(ctx, &self.preferences, reading, self.focus_mode);
        match self.view {
            View::Library => self.library_view(ctx),
            View::Book => self.book_view(ctx),
            View::Reader => self.reader_view(ctx),
            View::Offline => self.offline_view(ctx),
            View::Account => self.account_view(ctx),
        }
        let leaves = self.preferences.leaves && !self.focus_mode;
        self.atmosphere.overlay(ctx, leaves);
        self.panels(ctx);
        self.toast(ctx);
        self.update_ambient();
        self.sync_preferences(ctx);
    }
}

impl eframe::App for ReaderApp {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.frame(ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // Progress that is not sent before the process ends goes out on the next start.
        self.leave_reader();
        self.store().save();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{epub, prefs::THEMES, store::tests::Folder};
    use eframe::egui::{DroppedFile, Event as Input, Modifiers, Pos2, RawInput, Rect};
    use std::time::Instant;

    /// Runs the real interface without a window.
    pub struct Bench {
        pub ctx: Context,
        pub app: ReaderApp,
        pub folder: Folder,
        time: f64,
    }

    impl Bench {
        pub fn new(name: &str, endpoint: &str, token: Option<String>) -> Self {
            let ctx = Context::default();
            theme::setup(&ctx);
            let folder = Folder::new(name);
            let launch = Launch::new(Some(endpoint.into()), token).unwrap();
            let app = ReaderApp::open(&ctx, launch, None, folder.0.clone());
            Self {
                ctx,
                app,
                folder,
                time: 0.0,
            }
        }

        pub fn frame(&mut self, events: Vec<Input>) {
            self.input(events, Vec::new());
        }

        pub fn drop_files(&mut self, files: Vec<PathBuf>) {
            let files = files.into_iter().map(|path| DroppedFile {
                path: Some(path),
                ..Default::default()
            });
            self.input(Vec::new(), files.collect());
        }

        fn input(&mut self, events: Vec<Input>, dropped_files: Vec<DroppedFile>) {
            self.time += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 760.0))),
                time: Some(self.time),
                events,
                dropped_files,
                ..Default::default()
            };
            let app = &mut self.app;
            let _ = self.ctx.run(input, |ctx| app.frame(ctx));
        }

        pub fn frames(&mut self, count: usize) {
            (0..count).for_each(|_| self.frame(Vec::new()));
        }

        pub fn press(&mut self, key: Key) {
            let event = |pressed| Input::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![event(true), event(false)]);
        }

        pub fn wait(&mut self, what: &str, ready: impl Fn(&ReaderApp) -> bool) {
            let since = Instant::now();
            while !ready(&self.app) {
                assert!(since.elapsed() < Duration::from_secs(20), "{what}");
                thread::sleep(Duration::from_millis(10));
                self.frame(Vec::new());
            }
        }
    }

    #[test]
    fn a_local_book_can_be_read_with_the_keyboard_in_every_theme() {
        // Nothing listens on this port.
        let mut bench = Bench::new("reading", "http://127.0.0.1:9/api", None);
        let book = epub::parse(epub::tests::sample()).unwrap();
        bench.app.local.push(Arc::new(book));
        bench.wait("the error is shown", |app| app.library.error.is_some());
        let ctx = bench.ctx.clone();
        bench.app.read_local(&ctx, 0);
        bench.frames(3);
        assert_eq!(bench.app.reading.as_ref().unwrap().scroll().0, 0.0);

        bench.press(Key::Space);
        bench.frames(90);
        let (offset, bottom, anchor) = bench.app.reading.as_ref().unwrap().scroll();
        assert!(offset > 300.0 && anchor > 100, "{offset} {anchor}");
        // A larger font keeps the same words at the top.
        bench.app.preferences.font_size = 28;
        bench.frames(3);
        let (offset_now, bottom_now, anchor_now) = bench.app.reading.as_ref().unwrap().scroll();
        assert!(offset_now > offset && bottom_now > bottom);
        assert_eq!(anchor_now, anchor);

        bench.press(Key::End);
        bench.frames(120);
        let (offset, bottom, _) = bench.app.reading.as_ref().unwrap().scroll();
        assert!((offset - bottom).abs() < 2.0, "{offset} {bottom}");
        bench.press(Key::ArrowRight);
        bench.frames(3);
        assert_eq!(bench.app.reading.as_ref().unwrap().current, 1);

        for panel in [Panel::Contents, Panel::Bookmarks, Panel::Look, Panel::Voice] {
            bench.app.panel = Some(panel);
            bench.frames(20);
            assert!(bench.app.panel.is_some());
            bench.press(Key::Escape);
            assert!(bench.app.panel.is_none());
            bench.frames(20);
        }
        for _ in THEMES {
            let before = bench.app.preferences.theme.clone();
            bench.press(Key::D);
            bench.frames(2);
            assert_ne!(bench.app.preferences.theme, before);
        }
        bench.press(Key::F);
        assert!(bench.app.focus_mode);
        bench.press(Key::Escape);
        assert!(!bench.app.focus_mode);
        bench.press(Key::Escape);
        assert!(bench.app.view == View::Library);
        for view in [View::Offline, View::Account, View::Library] {
            bench.app.show(&ctx, view);
            bench.frames(3);
        }
        // Changes survive a restart although the API was never reachable.
        bench.frames(60);
        let saved = Store::open(&bench.folder.0, ADMIN);
        assert_eq!(saved.state.pending["fontSize"], 28);
    }
}
