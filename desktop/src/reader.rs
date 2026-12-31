//! Reading view: continuous text, spoken-word following, and the listening dock.

use std::{f32::consts::PI, sync::Arc, time::Duration};

use eframe::egui::{
    epaint::{
        text::{cursor::CCursor, Galley, LayoutJob, TextFormat},
        Vertex,
    },
    pos2,
    text_selection::LabelSelectionState,
    vec2, Align2, Area, CentralPanel, Color32, Context, CornerRadius, FontId, Frame, Id, Key,
    Label, Margin, Order, Pos2, Rect, ScrollArea, Sense, Slider, Stroke, TopBottomPanel, Ui,
    UiBuilder, Vec2, ViewportCommand, WidgetInfo, WidgetType,
};

use crate::{
    app::{ReaderApp, View},
    atmosphere::veil,
    epub::{Block, Book, Chapter},
    panels::Panel,
    prefs::{Preferences, THEMES},
    remote::{BookDetail, Bookmark, Voice},
    text::{audio_position, char_index, moment, reveal_stop, unit_offset, weather, Effect},
    theme::{
        animated, bar, busy, button, colors, column, display, error, icon_button, icon_text, mix,
        panel_frame, progress_bar, reading_font, side, slider_style, subtle, title, Icon, Tone,
    },
    tts::{Listening, Plan, Status},
};

const TOP: f32 = 44.0;
const FOOTER: f32 = 230.0;
/// Seconds after the last manual scroll before the position is saved.
const SAVE_AFTER: f64 = 1.5;
const WORDS_PER_MINUTE: usize = 200;
/// shortcut: after a jump only this much text gets the effect, so a paragraph never flashes whole.
const EFFECT_UNITS: usize = 240;

pub enum Source {
    Local(Arc<Book>),
    Remote(Arc<BookDetail>),
}

pub struct Reading {
    pub source: Source,
    pub title: String,
    pub titles: Vec<String>,
    pub current: usize,
    pub content: Option<Arc<Chapter>>,
    error: Option<String>,
    /// Identifies the running request; results of older ones are dropped.
    load: u64,
    next: Option<(usize, Arc<Chapter>)>,
    fetching_next: bool,
    /// Per paragraph: its dramatic effect, and its weather words as character ranges.
    effects: Vec<ParagraphEffects>,
    words: usize,

    layout: Option<LayoutKey>,
    /// Top of each paragraph, then the end of the text.
    tops: Vec<f32>,
    /// UTF-16 offset at the top edge of the window.
    anchor: usize,
    /// UTF-16 offset to show on the next frame.
    jump: Option<usize>,
    /// Scroll offset being eased towards.
    glide: Option<f32>,
    offset: f32,
    max_offset: f32,
    view_height: f32,
    moved_at: Option<f64>,

    follow: Follow,
    /// Paragraph whose effect is playing, and since when.
    lit: Option<(usize, f64)>,

    pub bookmarks: Vec<Bookmark>,
    pub query: String,
    pub reveal_current: bool,
}

type ParagraphEffects = (Option<Effect>, Vec<(usize, usize, Effect)>);

/// Width, pixel density and typography; heights are valid while these stay the same.
type LayoutKey = (u32, u32, String, u32, u64);

#[derive(Default)]
struct Follow {
    passage: Option<(usize, usize)>,
    range: (usize, usize),
    /// Spoken text ends here; what lies between `from` and `end` appeared at `since`.
    end: usize,
    from: usize,
    since: f64,
    /// The reader scrolled away; wait for the next passage.
    snoozed: bool,
    aimed: Option<usize>,
}

pub enum Action {
    Home,
    Go {
        chapter: usize,
        at: usize,
        by_voice: bool,
    },
    Listen,
    Stop,
    Focus,
    Bookmark,
    NextTheme,
    Open(Panel),
}

/// How one letter is drawn during an effect.
struct Look {
    offset: Vec2,
    alpha: f32,
    tint: (Color32, f32),
    scale: f32,
}

impl Look {
    const PLAIN: Self = Self {
        offset: Vec2::ZERO,
        alpha: 1.0,
        tint: (Color32::TRANSPARENT, 0.0),
        scale: 1.0,
    };

    fn apply(&self, letter: &mut [Vertex]) {
        let center = letter[0].pos.lerp(letter[3].pos, 0.5);
        for vertex in letter {
            vertex.pos = center + (vertex.pos - center) * self.scale + self.offset;
            vertex.color = mix(vertex.color, self.tint.0, self.tint.1).gamma_multiply(self.alpha);
        }
    }
}

/// CSS keyframes from globals.css for the text the voice has just reached.
fn spoken_look(fx: &str, time: f32, letter: usize, size: f32) -> Look {
    let accent = colors().accent;
    let ease = |t: f32| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(2);
    let late = time - letter.min(30) as f32 * 0.022;
    let mut look = Look::PLAIN;
    match fx {
        "fade" => look.alpha = ease(time / 0.6),
        "glow" => {
            look.alpha = 0.2 + 0.8 * ease(time / 0.45);
            look.tint = (accent, 1.0 - ((time - 0.45) / 0.55).clamp(0.0, 1.0));
        }
        "ink" => {
            // egui cannot blur, so the ink spreads by starting larger.
            look.alpha = ease(time / 0.9);
            look.scale = 1.35 - 0.35 * look.alpha;
        }
        "rise" => {
            look.alpha = ease(late / 0.5);
            look.offset.y = size * 0.6 * (1.0 - look.alpha);
        }
        "wave" => {
            let t = (late / 0.8).clamp(0.0, 1.0);
            let bump = |from: f32, to: f32| (((t - from) / (to - from)).clamp(0.0, 1.0) * PI).sin();
            look.offset.y = size * (0.1 * bump(0.45, 1.0) - 0.4 * bump(0.0, 0.55));
            look.tint = (accent, bump(0.0, 0.6));
        }
        _ => {}
    }
    look
}

/// Letters of weather words act out their meaning.
fn weather_look(effect: Effect, time: f32, letter: usize, size: f32) -> Look {
    let time = time - letter as f32 * 0.09;
    let length = match effect {
        Effect::Snow | Effect::Sun => 2.2,
        Effect::Fog => 2.4,
        Effect::Storm => 1.2,
        _ => 1.5,
    };
    let t = (time / length).clamp(0.0, 1.0);
    let part = |from: f32, to: f32| ((t - from) / (to - from)).clamp(0.0, 1.0);
    let rgb = Color32::from_rgb;
    let fading = 1.0 - part(0.7, 1.0);
    let mut look = Look::PLAIN;
    if t >= 1.0 {
        return look;
    }
    match effect {
        Effect::Rain => {
            look.alpha = part(0.0, 0.55);
            look.offset.y =
                size * (-0.9 * (1.0 - part(0.0, 0.55)) + 0.1 * (part(0.4, 1.0) * PI).sin());
            look.tint = (rgb(0x4f, 0x86, 0xd6), fading);
        }
        Effect::Snow => {
            look.alpha = part(0.0, 0.7);
            look.offset = vec2(-0.3, -0.7) * size * (1.0 - part(0.0, 0.7));
            look.tint = (rgb(0x5b, 0x9b, 0xd5), fading);
        }
        Effect::Wind => {
            look.alpha = part(0.0, 0.6);
            look.offset.x = size * (0.12 * (part(0.4, 1.0) * PI).sin() - (1.0 - part(0.0, 0.6)));
        }
        Effect::Fog => {
            look.alpha = t;
            look.scale = 1.0 + 0.35 * (1.0 - t);
        }
        Effect::Sun => {
            look.alpha = 0.3 + 0.7 * part(0.0, 0.45);
            look.tint = (rgb(0xd9, 0x8b, 0x00), 1.0 - part(0.45, 1.0));
        }
        _ => {
            look.alpha = if t < 0.12 {
                t / 0.12
            } else if t < 0.36 {
                0.15 + 0.85 * (part(0.12, 0.36) * 2.0 - 1.0).abs()
            } else {
                1.0
            };
            look.tint = (rgb(0x7b, 0x93, 0xff), 1.0 - part(0.36, 1.0));
        }
    }
    look
}

fn paragraph(block: &Block, preferences: &Preferences, width: f32) -> LayoutJob {
    let size = preferences.font_size as f32;
    let (font, line_height) = if block.heading {
        (FontId::new(size * 1.6, display()), size * 2.0)
    } else {
        let line_height = size * preferences.line_height as f32;
        (
            FontId::new(size, reading_font(&preferences.font)),
            line_height,
        )
    };
    let format = TextFormat {
        font_id: font,
        color: colors().ink,
        line_height: Some(line_height),
        ..Default::default()
    };
    let mut job = LayoutJob::single_section(block.text.clone(), format);
    job.wrap.max_width = width;
    job
}

/// Changes how single letters are drawn; `look` gets the character index in the paragraph.
fn restyle(galley: &mut Galley, mut look: impl FnMut(usize) -> Option<Look>) {
    let mut index = 0;
    for row in &mut galley.rows {
        let mut vertex = row.visuals.glyph_vertex_range.start;
        for glyph in &row.glyphs {
            if !glyph.uv_rect.is_nothing() {
                let letter = row.visuals.mesh.vertices.get_mut(vertex..vertex + 4);
                if let (Some(letter), Some(look)) = (letter, look(index)) {
                    look.apply(letter);
                }
                vertex += 4;
            }
            index += 1;
        }
    }
}

/// One rectangle per line that covers the characters `from..to`.
fn covered(galley: &Galley, from: usize, to: usize) -> Vec<Rect> {
    let mut first = 0;
    let mut areas = Vec::new();
    for row in &galley.rows {
        let count = row.glyphs.len();
        let (start, end) = (from.max(first), to.min(first + count));
        if start < end {
            let left = row.glyphs[start - first].pos.x;
            let last = &row.glyphs[end - first - 1];
            let x = left..=last.pos.x + last.advance_width;
            areas.push(Rect::from_x_y_ranges(x, row.rect.y_range()));
        }
        first += count;
    }
    areas
}

impl Reading {
    fn new(source: Source, title: String, titles: Vec<String>) -> Self {
        Self {
            source,
            title,
            titles,
            current: 0,
            content: None,
            error: None,
            load: 0,
            next: None,
            fetching_next: false,
            effects: Vec::new(),
            words: 0,
            layout: None,
            tops: Vec::new(),
            anchor: 0,
            jump: None,
            glide: None,
            offset: 0.0,
            max_offset: 0.0,
            view_height: 0.0,
            moved_at: None,
            follow: Follow::default(),
            lit: None,
            bookmarks: Vec::new(),
            query: String::new(),
            reveal_current: false,
        }
    }

    pub fn book_id(&self) -> Option<&str> {
        match &self.source {
            Source::Local(_) => None,
            Source::Remote(detail) => Some(&detail.id),
        }
    }

    pub fn chapter_index(&self, id: &str) -> Option<usize> {
        match &self.source {
            Source::Local(_) => None,
            Source::Remote(detail) => {
                let mut chapters = detail.chapters.iter().flatten();
                chapters.position(|chapter| chapter.id == id)
            }
        }
    }

    fn set_content(&mut self, content: Arc<Chapter>, at: usize) {
        self.effects = content
            .blocks
            .iter()
            .map(|block| (moment(&block.text), weather(&block.text)))
            .collect();
        let words = |block: &Block| block.text.split_whitespace().count();
        self.words = content.blocks.iter().map(words).sum();
        self.content = Some(content);
        self.error = None;
        self.layout = None;
        self.anchor = at;
        self.jump = Some(at);
        self.glide = None;
        self.moved_at = None;
        self.lit = None;
    }

    fn lay_out(&mut self, ctx: &Context, preferences: &Preferences, width: f32) {
        let Some(content) = &self.content else { return };
        let (font, size, line_height, _) = preferences.typography();
        let density = ctx.pixels_per_point().to_bits();
        let key = (
            width.to_bits(),
            density,
            font.to_owned(),
            size,
            line_height.to_bits(),
        );
        if self.layout.as_ref() == Some(&key) {
            return;
        }
        // shortcut: lays out the whole chapter at once; split it if megabyte chapters feel slow.
        let mut y = TOP;
        if !content.titled() {
            y += self.title_galley(ctx, preferences, width).size().y + size as f32;
        }
        let gap = size as f32 * 0.85;
        self.tops.clear();
        for block in &content.blocks {
            self.tops.push(y);
            let job = paragraph(block, preferences, width);
            y += ctx.fonts(|fonts| fonts.layout_job(job)).size().y + gap;
        }
        self.tops.push(y);
        self.layout = Some(key);
        // Keeps the same words at the top when the text reflows.
        self.jump.get_or_insert(self.anchor);
    }

    fn title_galley(&self, ctx: &Context, preferences: &Preferences, width: f32) -> Arc<Galley> {
        let block = Block {
            heading: true,
            text: self.titles[self.current].clone(),
            start: 0,
        };
        let job = paragraph(&block, preferences, width);
        ctx.fonts(|fonts| fonts.layout_job(job))
    }

    /// Top of the line that contains the UTF-16 offset.
    fn line_top(&self, ctx: &Context, preferences: &Preferences, width: f32, at: usize) -> f32 {
        let Some(content) = &self.content else {
            return 0.0;
        };
        let after = content.blocks.partition_point(|block| block.start <= at);
        let Some(index) = after.checked_sub(1).filter(|_| at > 0) else {
            return 0.0;
        };
        let block = &content.blocks[index];
        let job = paragraph(block, preferences, width);
        let galley = ctx.fonts(|fonts| fonts.layout_job(job));
        let cursor = CCursor::new(char_index(&block.text, at - block.start));
        self.tops[index] + galley.pos_from_ccursor(cursor).top()
    }

    fn position_at(&self, ctx: &Context, preferences: &Preferences, width: f32, y: f32) -> usize {
        let Some(content) = &self.content else {
            return 0;
        };
        let count = content.blocks.len();
        let after = self.tops[..count].partition_point(|top| *top <= y);
        let Some(index) = after.checked_sub(1) else {
            return 0;
        };
        let block = &content.blocks[index];
        let job = paragraph(block, preferences, width);
        let galley = ctx.fonts(|fonts| fonts.layout_job(job));
        let cursor = galley.cursor_from_pos(vec2(0.0, y - self.tops[index]));
        block.start + unit_offset(&block.text, cursor.ccursor.index)
    }

    /// Share of the chapter that has been read.
    fn share(&self) -> f32 {
        if self.max_offset <= 0.0 {
            return 1.0;
        }
        (self.offset / self.max_offset).clamp(0.0, 1.0)
    }

    /// Position worth saving: the end counts as read once it is on screen.
    fn place(&self) -> usize {
        match &self.content {
            Some(content) if self.offset >= self.max_offset - 2.0 => content.text.len(),
            _ => self.anchor,
        }
    }

    /// Offset, largest offset and the UTF-16 position at the top.
    #[cfg(test)]
    pub fn scroll(&self) -> (f32, f32, usize) {
        (self.offset, self.max_offset, self.anchor)
    }

    fn steer(&mut self, target: f32) {
        self.glide = Some(target.clamp(0.0, self.max_offset));
        self.follow.snoozed = true;
    }

    /// Next frame's offset while easing towards the target.
    fn advance_glide(&mut self, ctx: &Context) -> Option<f32> {
        let target = self.glide?.clamp(0.0, self.max_offset);
        let (interrupted, elapsed) = ctx.input(|input| {
            (
                input.smooth_scroll_delta.y != 0.0 || input.pointer.any_down(),
                input.stable_dt.min(0.05),
            )
        });
        if interrupted {
            self.glide = None;
            return None;
        }
        let distance = target - self.offset;
        if distance.abs() <= 1.0 || !animated(ctx) {
            self.glide = None;
            return Some(target);
        }
        ctx.request_repaint();
        let step = distance.abs() * (1.0 - (-14.0 * elapsed).exp());
        Some(self.offset + distance.signum() * step.max(1.0))
    }

    /// Moves the highlight with the voice.
    fn follow_voice(&mut self, ctx: &Context, preferences: &Preferences, status: &Status) {
        let Some(content) = &self.content else { return };
        let now = ctx.input(|input| input.time);
        let follow = &mut self.follow;
        let passage = Some((status.chapter, status.index));
        if follow.passage != passage {
            *follow = Follow {
                passage,
                end: status.range.0,
                from: status.range.0,
                since: now,
                ..Default::default()
            };
        }
        follow.range = status.range;
        let by_letter = matches!(preferences.follow.as_str(), "word" | "sentence");
        if status.paused || !by_letter || !animated(ctx) {
            (follow.end, follow.from) = (status.range.1, status.range.1);
        } else if status.loading {
            (follow.end, follow.from) = (status.range.0, status.range.0);
        } else {
            let time = status.time + preferences.follow_lead;
            let at = audio_position(
                &content.text,
                status.range,
                time,
                status.duration,
                &status.marks,
            );
            let sentence = preferences.follow == "sentence";
            let end = reveal_stop(&content.text, at, status.range.1, sentence);
            if end != follow.end {
                follow.from = follow.end.min(end).max(end.saturating_sub(EFFECT_UNITS));
                (follow.end, follow.since) = (end, now);
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    /// Keeps the spoken line on screen unless the reader is looking elsewhere.
    fn chase_voice(&mut self, ctx: &Context, preferences: &Preferences, width: f32) {
        let follow = &self.follow;
        let at = if follow.end < follow.range.1 {
            follow.end
        } else {
            follow.range.0
        };
        if follow.passage.is_none() || follow.snoozed || follow.aimed == Some(at) {
            return;
        }
        let y = self.line_top(ctx, preferences, width, at);
        self.follow.aimed = Some(at);
        let height = self.view_height;
        if y < self.offset + height * 0.12 || y > self.offset + height * 0.7 {
            self.glide = Some((y - height * 0.3).clamp(0.0, self.max_offset));
        }
    }
}

impl ReaderApp {
    /// Opens the chosen library book at a chapter and UTF-16 offset.
    pub fn read(&mut self, ctx: &Context, chapter: usize, at: usize) {
        let Some(detail) = self.book.as_ref().and_then(|page| page.detail.clone()) else {
            return;
        };
        let chapters = detail.chapters.as_deref().unwrap_or_default();
        if chapter >= chapters.len() {
            self.fail("Sách này chưa có chương để đọc.");
            return;
        }
        let titles = chapters
            .iter()
            .map(|chapter| chapter.title.clone())
            .collect();
        let name = detail.title.clone();
        self.enter(
            ctx,
            Reading::new(Source::Remote(detail), name, titles),
            chapter,
            at,
        );
        self.load_bookmarks(ctx);
    }

    pub fn read_local(&mut self, ctx: &Context, index: usize) {
        let book = self.local[index].clone();
        let titles = book
            .chapters
            .iter()
            .map(|chapter| chapter.title.clone())
            .collect();
        let name = book.title.clone();
        self.enter(ctx, Reading::new(Source::Local(book), name, titles), 0, 0);
    }

    fn enter(&mut self, ctx: &Context, mut reading: Reading, chapter: usize, at: usize) {
        self.leave_reader();
        self.load_chapter(ctx, &mut reading, chapter, at);
        self.save_place(&reading, at);
        self.reading = Some(reading);
        self.show(ctx, View::Reader);
    }

    /// Stops the voice and keeps the last position.
    pub fn leave_reader(&mut self) {
        self.stop_listening();
        if let Some(reading) = self.reading.take() {
            if reading.moved_at.is_some() {
                self.save_place(&reading, reading.place());
            }
        }
        self.focus_mode = false;
    }

    pub fn stop_listening(&mut self) {
        let Some(listening) = self.listening.take() else {
            return;
        };
        if let (Some(place), Some(page)) = (listening.position(), &mut self.book) {
            page.progress = page.progress.max(Some(place));
        }
        if let Some(reading) = &mut self.reading {
            reading.follow = Follow::default();
        }
    }

    fn save_place(&mut self, reading: &Reading, at: usize) {
        let (Source::Remote(detail), Some(saver)) = (&reading.source, &self.saver) else {
            return;
        };
        if let Some(progress) = Self::progress_at(detail, reading.current, at) {
            saver.queue(&detail.id, progress);
        }
        if let Some(page) = &mut self.book {
            page.progress = page.progress.max(Some((reading.current, at)));
        }
    }

    fn load_chapter(&mut self, ctx: &Context, reading: &mut Reading, chapter: usize, at: usize) {
        self.loads += 1;
        reading.load = self.loads;
        reading.current = chapter;
        reading.content = None;
        reading.error = None;
        reading.follow = Follow::default();
        let name = format!("{} · {} · Gác Sách", reading.titles[chapter], reading.title);
        ctx.send_viewport_cmd(ViewportCommand::Title(name));
        let detail = match &reading.source {
            Source::Local(book) => {
                let content = book.chapters[chapter].clone();
                reading.set_content(content, at);
                return;
            }
            Source::Remote(detail) => detail,
        };
        if let Some((_, content)) = reading.next.take_if(|next| next.0 == chapter) {
            reading.set_content(content, at);
            return;
        }
        let (Some(client), Some(chapters)) = (self.client.clone(), &detail.chapters) else {
            return;
        };
        let (book, id, load) = (
            detail.id.clone(),
            chapters[chapter].id.clone(),
            reading.load,
        );
        self.run(
            ctx,
            move || client.chapter(&book, &id),
            move |app, _, result| {
                let current = app.reading.as_mut().filter(|reading| reading.load == load);
                let Some(reading) = current else { return };
                match result {
                    Ok(content) => reading.set_content(Arc::new(content), at),
                    Err(error) => reading.error = Some(error.message),
                }
            },
        );
    }

    fn prefetch(&mut self, ctx: &Context, reading: &mut Reading) {
        let chapter = reading.current + 1;
        let known = reading.next.as_ref().is_some_and(|next| next.0 == chapter);
        let due = reading.content.is_some() && reading.share() >= 0.7;
        let Source::Remote(detail) = &reading.source else {
            return;
        };
        let next = detail.chapters.as_ref().and_then(|list| list.get(chapter));
        let (Some(next), Some(client)) = (next, self.client.clone()) else {
            return;
        };
        if !due || known || reading.fetching_next {
            return;
        }
        reading.fetching_next = true;
        let (book, id, load) = (detail.id.clone(), next.id.clone(), reading.load);
        self.run(
            ctx,
            move || client.chapter(&book, &id),
            move |app, _, result| {
                let Some(reading) = &mut app.reading else {
                    return;
                };
                reading.fetching_next = false;
                // A failed attempt is repeated when the reader gets there.
                if let (Ok(content), true) = (result, reading.load == load) {
                    reading.next = Some((chapter, Arc::new(content)));
                }
            },
        );
    }

    pub fn load_bookmarks(&mut self, ctx: &Context) {
        let book = self.reading.as_ref().and_then(Reading::book_id);
        let (Some(book), Some(client)) = (book.map(str::to_owned), self.client.clone()) else {
            return;
        };
        let asked = book.clone();
        self.run(
            ctx,
            move || client.bookmarks(&book),
            move |app, _, result| {
                let reading = app.reading.as_mut();
                let reading = reading.filter(|reading| reading.book_id() == Some(&asked));
                if let (Some(reading), Ok(bookmarks)) = (reading, result) {
                    reading.bookmarks = bookmarks;
                }
            },
        );
    }

    fn add_bookmark(&mut self, ctx: &Context, reading: &Reading) {
        let (Source::Remote(detail), Some(client)) = (&reading.source, self.client.clone()) else {
            self.tell(ctx, "Dấu trang chỉ dùng cho sách trong thư viện.", None);
            return;
        };
        let Some(progress) = Self::progress_at(detail, reading.current, reading.anchor) else {
            return;
        };
        let book = detail.id.clone();
        self.run(
            ctx,
            move || client.add_bookmark(&book, &progress.chapter_id, progress.character_position),
            |app, ctx, result| match result {
                Ok(()) => {
                    app.tell(ctx, "Đã lưu dấu trang.", None);
                    app.load_bookmarks(ctx);
                }
                Err(error) => app.fail(error.message),
            },
        );
    }

    /// The saved voice, or one that needs no outside service.
    pub fn voice(&self) -> Option<&Voice> {
        let saved = self.preferences.tts_voice_id.as_deref();
        let voices = &self.voices;
        let by_provider = |name| voices.iter().find(|voice| voice.provider == name);
        voices
            .iter()
            .find(|voice| Some(voice.id.as_str()) == saved)
            .or_else(|| by_provider("vieneu"))
            .or_else(|| by_provider("local"))
            .or_else(|| voices.first())
    }

    /// Changes whenever the audio itself has to be made again.
    fn voice_key(&self, book: &str) -> String {
        let preferences = &self.preferences;
        format!(
            "{:?}",
            (
                self.voice().map(|voice| &voice.id),
                &preferences.tts_male_voice_id,
                &preferences.tts_female_voice_id,
                preferences.tts_dialogue,
                self.voicing.rate,
                self.voicing.pitch,
                self.store().state.cast.get(book),
            )
        )
    }

    fn listen(
        &mut self,
        ctx: &Context,
        reading: &mut Reading,
        (chapter, from): (usize, usize),
        paused: bool,
    ) {
        let (Source::Remote(detail), Some(client), Some(saver)) =
            (&reading.source, self.client.clone(), self.saver.clone())
        else {
            return;
        };
        let Some(voice) = self.voice().cloned() else {
            self.fail("Chưa có giọng đọc khả dụng. Hãy mở app bằng mục 8 trong Reader menu.");
            return;
        };
        let preferences = &self.preferences;
        let find = |id: &Option<String>| {
            let id = id.as_ref()?;
            self.voices.iter().find(|voice| voice.id == *id).cloned()
        };
        let plan = Plan {
            chapters: detail
                .chapters
                .iter()
                .flatten()
                .map(|c| c.id.clone())
                .collect(),
            voice,
            male: find(&preferences.tts_male_voice_id),
            female: find(&preferences.tts_female_voice_id),
            rate: self.voicing.rate,
            pitch: self.voicing.pitch,
            dialogue: preferences.tts_dialogue.unwrap_or(false),
            cast: self
                .store()
                .state
                .cast
                .get(&detail.id)
                .cloned()
                .unwrap_or_default(),
        };
        self.listening_key = self.voice_key(&detail.id);
        // The previous voice stops before the new one starts.
        self.listening = None;
        reading.follow = Follow::default();
        let book = detail.clone();
        let started = Listening::start(
            ctx,
            client,
            plan,
            chapter,
            from,
            (self.voicing.volume as f32, self.voicing.speed),
            paused,
            Box::new(move |chapter, at| {
                if let Some(progress) = Self::progress_at(&book, chapter, at) {
                    saver.queue(&book.id, progress);
                }
            }),
        );
        match started {
            Ok(listening) => self.listening = Some(listening),
            Err(message) => self.fail(message),
        }
    }

    #[cfg(test)]
    pub fn listen_from(&mut self, ctx: &Context, at: usize) {
        let mut reading = self.reading.take().unwrap();
        let chapter = reading.current;
        self.listen(ctx, &mut reading, (chapter, at), false);
        self.reading = Some(reading);
    }

    /// Continues at the same words after a change of voice.
    fn renew_voice(&mut self, ctx: &Context, reading: &mut Reading) {
        let (Some(listening), Some(book)) = (&self.listening, reading.book_id()) else {
            return;
        };
        let changed = self.voice_key(book) != self.listening_key;
        if !changed || ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        let place = listening
            .position()
            .unwrap_or((reading.current, reading.anchor));
        let paused = listening.status().paused;
        self.listen(ctx, reading, place, paused);
    }

    /// Opens another chapter of the current book, as chosen by the reader.
    pub fn jump_to(&mut self, ctx: &Context, chapter: usize, at: usize) {
        let action = Action::Go {
            chapter,
            at,
            by_voice: false,
        };
        if let Some(reading) = self.reading.take() {
            self.act(ctx, reading, action);
        }
    }

    fn act(&mut self, ctx: &Context, mut reading: Reading, action: Action) {
        match action {
            Action::Home => {
                let local = reading.book_id().is_none();
                self.reading = Some(reading);
                self.leave_reader();
                self.show(ctx, if local { View::Library } else { View::Book });
                return;
            }
            Action::Go {
                chapter,
                at,
                by_voice,
            } => {
                if chapter < reading.titles.len() {
                    if !by_voice {
                        self.stop_listening();
                    }
                    self.load_chapter(ctx, &mut reading, chapter, at);
                    if !by_voice {
                        self.save_place(&reading, at);
                    }
                }
            }
            Action::Listen => {
                let from = (reading.current, reading.anchor);
                self.listen(ctx, &mut reading, from, false);
            }
            Action::Stop => {
                self.stop_listening();
                reading.follow = Follow::default();
            }
            Action::Bookmark => self.add_bookmark(ctx, &reading),
            Action::NextTheme => {
                let current = THEMES
                    .iter()
                    .position(|theme| theme.0 == self.preferences.theme);
                let next = (current.unwrap_or(0) + 1) % THEMES.len();
                self.preferences.theme = THEMES[next].0.into();
            }
            Action::Open(panel) => {
                reading.reveal_current = true;
                self.panel = Some(panel);
            }
            Action::Focus => {
                self.focus_mode = !self.focus_mode;
                let first = !std::mem::replace(&mut self.store().state.focus_hint_seen, true);
                if first && self.focus_mode {
                    self.store().save();
                    self.tell(ctx, "Chế độ tập trung. Nhấn F hoặc Esc để thoát.", None);
                }
            }
        }
        self.reading = Some(reading);
    }

    fn reader_keys(&self, ctx: &Context, reading: &mut Reading) -> Option<Action> {
        // Text fields and open panels keep their own keys.
        if self.panel.is_some() || ctx.wants_keyboard_input() {
            return None;
        }
        let focused = ctx.memory(|memory| memory.focused().is_some());
        let last = reading.titles.len() - 1;
        let page = reading.view_height * 0.88;
        let from = reading.glide.unwrap_or(reading.offset);
        let bottom = reading.max_offset;
        let (action, target) = ctx.input(|input| {
            let pressed = |key| input.key_pressed(key);
            if input.modifiers.command || input.modifiers.alt {
                return (None, None);
            }
            let go = |chapter| {
                Some(Action::Go {
                    chapter,
                    at: 0,
                    by_voice: false,
                })
            };
            let action = if pressed(Key::Escape) {
                Some(if self.focus_mode {
                    Action::Focus
                } else {
                    Action::Home
                })
            } else if pressed(Key::F) {
                Some(Action::Focus)
            } else if pressed(Key::T) {
                Some(Action::Open(Panel::Contents))
            } else if pressed(Key::B) {
                Some(Action::Bookmark)
            } else if pressed(Key::D) {
                Some(Action::NextTheme)
            } else if !focused && pressed(Key::ArrowLeft) && reading.current > 0 {
                go(reading.current - 1)
            } else if !focused && pressed(Key::ArrowRight) && reading.current < last {
                go(reading.current + 1)
            } else {
                None
            };
            let space = !focused && pressed(Key::Space);
            let target = if pressed(Key::Home) {
                Some(0.0)
            } else if pressed(Key::End) {
                Some(bottom)
            } else if pressed(Key::PageDown) || space && !input.modifiers.shift {
                Some(from + page)
            } else if pressed(Key::PageUp) || space {
                Some(from - page)
            } else if !focused && pressed(Key::ArrowDown) {
                Some(from + 60.0)
            } else if !focused && pressed(Key::ArrowUp) {
                Some(from - 60.0)
            } else {
                None
            };
            (action, target)
        });
        if let Some(target) = target {
            reading.steer(target);
            reading.moved_at = Some(ctx.input(|input| input.time));
        }
        action
    }

    pub fn reader_view(&mut self, ctx: &Context) {
        let Some(mut reading) = self.reading.take() else {
            self.show(ctx, View::Library);
            return;
        };
        let zoom = ctx.input(|input| {
            let pressed = |key| input.key_pressed(key);
            match input.modifiers.command {
                true if pressed(Key::Plus) || pressed(Key::Equals) => 1,
                true if pressed(Key::Minus) => -1,
                _ => 0,
            }
        });
        let size = &mut self.preferences.font_size;
        *size = size.saturating_add_signed(zoom).clamp(16, 28);
        let mut action = self.reader_keys(ctx, &mut reading);

        let status = self.listening.as_ref().map(Listening::status);
        match self.listening.as_ref().and_then(Listening::finished) {
            Some(result) => {
                self.listening = None;
                reading.follow = Follow::default();
                if let Err(message) = result {
                    self.fail(message);
                }
            }
            None => match &status {
                // Nothing to show until the passages of the chapter are known.
                Some(status) if status.count == 0 => {}
                Some(status) if status.chapter != reading.current => {
                    action = action.or(Some(Action::Go {
                        chapter: status.chapter,
                        at: status.range.0,
                        by_voice: true,
                    }));
                }
                Some(status) => reading.follow_voice(ctx, &self.preferences, status),
                None => {}
            },
        }

        if !self.focus_mode {
            self.reader_header(ctx, &reading, &mut action);
            self.dock(ctx, &reading, status.as_ref(), &mut action);
        }
        let moved = self.reader_text(ctx, &mut reading, &mut action);
        if self.focus_mode {
            let place = vec2(-16.0, 14.0);
            Area::new(Id::new("leave-focus"))
                .order(Order::Middle)
                .anchor(Align2::RIGHT_TOP, place)
                .show(ctx, |ui| {
                    let near = ui.rect_contains_pointer(ui.max_rect().expand(80.0));
                    ui.set_opacity(if near { 1.0 } else { 0.35 });
                    let label = "Thoát chế độ tập trung (F)";
                    if icon_button(ui, true, Icon::Focus, label, Tone::Outline).clicked() {
                        action = Some(Action::Focus);
                    }
                });
        }

        let now = ctx.input(|input| input.time);
        if moved {
            reading.moved_at = Some(now);
        }
        if let Some(since) = reading.moved_at {
            if self.listening.is_some() {
                // While listening, the voice decides what counts as read.
                reading.moved_at = None;
            } else if now - since >= SAVE_AFTER {
                self.save_place(&reading, reading.place());
                reading.moved_at = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(SAVE_AFTER - (now - since)));
            }
        }
        self.prefetch(ctx, &mut reading);
        self.renew_voice(ctx, &mut reading);
        match action {
            Some(action) => {
                self.act(ctx, reading, action);
                ctx.request_repaint();
            }
            None => self.reading = Some(reading),
        }
    }

    fn reader_header(&mut self, ctx: &Context, reading: &Reading, action: &mut Option<Action>) {
        let frame = Frame::new().outer_margin(Margin {
            left: 12,
            right: 12,
            top: 10,
            bottom: 4,
        });
        TopBottomPanel::top("reader-header")
            .frame(frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                panel_frame()
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let rect = bar(ui, 36.0);
                        let narrow = rect.width() < 760.0;
                        let mut left = side(ui, rect, "left", false);
                        let back = if reading.book_id().is_some() {
                            "Về sách"
                        } else {
                            "Thư viện"
                        };
                        if icon_text(&mut left, true, Icon::Back, back, Tone::Quiet).clicked() {
                            *action = Some(Action::Home);
                        }
                        let contents = "Mục lục và dấu trang (T)";
                        let list = if narrow {
                            icon_button(&mut left, true, Icon::List, contents, Tone::Quiet)
                        } else {
                            icon_text(&mut left, true, Icon::List, "Mục lục", Tone::Quiet)
                                .on_hover_text(contents)
                        };
                        if list.clicked() {
                            *action = Some(Action::Open(Panel::Contents));
                        }
                        let mut right = side(ui, rect, "right", true);
                        let label = "Chế độ tập trung (F)";
                        if icon_button(&mut right, true, Icon::Focus, label, Tone::Quiet).clicked()
                        {
                            *action = Some(Action::Focus);
                        }
                        if reading.book_id().is_some() {
                            let label = "Lưu dấu trang (B)";
                            let icon = Icon::Bookmark;
                            if icon_button(&mut right, true, icon, label, Tone::Quiet).clicked() {
                                *action = Some(Action::Bookmark);
                            }
                        }
                        if button(&mut right, true, "Aa", Tone::Quiet)
                            .on_hover_text("Chữ và không gian")
                            .clicked()
                        {
                            *action = Some(Action::Open(Panel::Look));
                        }
                        let middle = Rect::from_min_max(
                            pos2(left.min_rect().right() + 12.0, rect.top()),
                            pos2(right.min_rect().left() - 12.0, rect.bottom()),
                        );
                        if middle.width() > 60.0 {
                            let text = title(&reading.title, 16.0);
                            side(ui, middle, "book", false)
                                .add_sized(middle.size(), Label::new(text).truncate())
                                .on_hover_text(&reading.title);
                        }
                    });
            });
    }

    fn dock(
        &mut self,
        ctx: &Context,
        reading: &Reading,
        status: Option<&Status>,
        action: &mut Option<Action>,
    ) {
        let frame = Frame::new().outer_margin(Margin {
            left: 12,
            right: 12,
            top: 4,
            bottom: 10,
        });
        TopBottomPanel::bottom("dock")
            .frame(frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                panel_frame()
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let rect = bar(ui, 38.0);
                        let mut left = side(ui, rect, "voice", false);
                        if reading.book_id().is_some() {
                            self.voice_buttons(&mut left, reading, status, action);
                        }
                        let mut right = side(ui, rect, "chapters", true);
                        let last = reading.titles.len() - 1;
                        let go = |chapter| {
                            Some(Action::Go {
                                chapter,
                                at: 0,
                                by_voice: false,
                            })
                        };
                        let more = reading.current < last;
                        let label = "Chương sau (→)";
                        if icon_button(&mut right, more, Icon::Next, label, Tone::Outline).clicked()
                        {
                            *action = go(reading.current + 1);
                        }
                        right.label(subtle(format!("{}/{}", reading.current + 1, last + 1)));
                        let label = "Chương trước (←)";
                        let less = reading.current > 0;
                        if icon_button(&mut right, less, Icon::Back, label, Tone::Outline).clicked()
                        {
                            *action = go(reading.current - 1);
                        }
                        let middle = Rect::from_min_max(
                            pos2(left.min_rect().right() + 14.0, rect.top()),
                            pos2(right.min_rect().left() - 14.0, rect.bottom()),
                        );
                        if middle.width() < 90.0 {
                            return;
                        }
                        let mut middle_ui = side(ui, middle, "progress", false);
                        match (status, &self.listening) {
                            (Some(status), Some(listening)) if status.count > 0 => {
                                seek_bar(&mut middle_ui, listening, status, middle.width());
                            }
                            _ if reading.content.is_none() => {}
                            _ => {
                                let text = progress_text(reading);
                                middle_ui.add(Label::new(subtle(text)).truncate());
                            }
                        }
                    });
            });
    }

    fn voice_buttons(
        &mut self,
        ui: &mut Ui,
        reading: &Reading,
        status: Option<&Status>,
        action: &mut Option<Action>,
    ) {
        if let (Some(status), Some(listening)) = (status, &self.listening) {
            let first = status.index == 0;
            if icon_button(ui, !first, Icon::Back, "Đoạn trước", Tone::Quiet).clicked() {
                listening.go(status.index - 1);
            }
            let (icon, label) = match (status.paused, status.loading) {
                (true, _) => (Icon::Play, "Tiếp tục"),
                (_, true) => (Icon::Pause, "Đang tạo…"),
                _ => (Icon::Pause, "Tạm dừng"),
            };
            if icon_text(ui, true, icon, label, Tone::Primary).clicked() {
                listening.toggle();
            }
            let more = status.index + 1 < status.count;
            if icon_button(ui, more, Icon::Next, "Đoạn sau", Tone::Quiet).clicked() {
                listening.go(status.index + 1);
            }
            if icon_button(ui, true, Icon::Stop, "Dừng nghe", Tone::Quiet).clicked() {
                *action = Some(Action::Stop);
            }
        } else {
            let content = reading.content.as_ref();
            let ready = content.is_some_and(|content| !content.blocks.is_empty())
                && !self.voices.is_empty();
            if icon_text(ui, ready, Icon::Play, "Nghe chương", Tone::Primary)
                .on_hover_text("Đọc từ vị trí đang xem và tự sang chương sau")
                .clicked()
            {
                *action = Some(Action::Listen);
            }
        }
        if icon_button(ui, true, Icon::Tune, "Giọng và tốc độ", Tone::Quiet).clicked() {
            *action = Some(Action::Open(Panel::Voice));
        }
    }

    /// Draws the chapter; true when the reader scrolled by hand.
    fn reader_text(
        &mut self,
        ctx: &Context,
        reading: &mut Reading,
        action: &mut Option<Action>,
    ) -> bool {
        let mut moved = false;
        CentralPanel::default().frame(Frame::new()).show(ctx, |ui| {
            if reading.content.is_none() {
                let screen = ui.max_rect();
                if colors().photo {
                    veil(
                        ui.painter(),
                        screen.shrink2(vec2(screen.width() * 0.2, 0.0)),
                    );
                }
                column(ui, 640.0, |ui| {
                    ui.add_space(64.0);
                    let Some(message) = &reading.error else {
                        busy(ui, "Đang tải chương…");
                        return;
                    };
                    error(ui, message);
                    ui.add_space(8.0);
                    if button(ui, true, "Thử lại", Tone::Primary).clicked() {
                        let (chapter, at) = (reading.current, reading.anchor);
                        *action = Some(Action::Go {
                            chapter,
                            at,
                            by_voice: true,
                        });
                    }
                });
                return;
            }
            let preferences = self.preferences.clone();
            let font = FontId::new(
                preferences.font_size as f32,
                reading_font(&preferences.font),
            );
            let digit = ui.fonts(|fonts| fonts.glyph_width(&font, '0'));
            let width = (digit * preferences.column_width as f32)
                .min(ui.available_width() - 48.0)
                .max(120.0)
                .round();
            reading.lay_out(ctx, &preferences, width);
            reading.chase_voice(ctx, &preferences, width);

            let jumped = reading.jump.take();
            let target = match jumped {
                Some(at) => {
                    reading.glide = None;
                    let top = reading.line_top(ctx, &preferences, width, at);
                    Some((top - 20.0).max(0.0))
                }
                None => reading.advance_glide(ctx),
            };
            let total = reading.tops.last().copied().unwrap_or(TOP) + FOOTER;
            let mut area = ScrollArea::vertical()
                .id_salt("text")
                .auto_shrink([false, false]);
            if let Some(offset) = target {
                area = area.vertical_scroll_offset(offset);
            }
            let output = area.show(ui, |ui| {
                let size = vec2(ui.available_width(), total);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let left = rect.left() + ((rect.width() - width) / 2.0).round();
                if colors().photo {
                    let middle =
                        Rect::from_x_y_ranges(left..=left + width, ui.clip_rect().y_range());
                    veil(ui.painter(), middle);
                }
                self.paragraphs(ui, reading, &preferences, pos2(left, rect.top()), width);
                let end = pos2(left, rect.bottom() - FOOTER);
                let footer = Rect::from_min_size(end, vec2(width, FOOTER));
                if ui.is_rect_visible(footer) {
                    let mut ui = ui.new_child(UiBuilder::new().max_rect(footer));
                    chapter_footer(&mut ui, reading, action);
                }
            });

            let before = reading.offset;
            reading.offset = output.state.offset.y;
            reading.view_height = output.inner_rect.height();
            reading.max_offset = (output.content_size.y - reading.view_height).max(0.0);
            if jumped.is_none() && (reading.offset - before).abs() > 0.5 {
                let y = reading.offset + 20.0;
                reading.anchor = reading.position_at(ctx, &preferences, width, y);
                if target.is_none() {
                    moved = true;
                    reading.follow.snoozed = true;
                }
            }
            let rect = ui.max_rect();
            let line = Rect::from_min_size(rect.min, vec2(rect.width() * reading.share(), 2.0));
            ui.painter()
                .rect_filled(line, CornerRadius::ZERO, colors().accent);
        });
        moved
    }

    fn paragraphs(
        &mut self,
        ui: &mut Ui,
        reading: &mut Reading,
        preferences: &Preferences,
        origin: Pos2,
        width: f32,
    ) {
        let Some(content) = reading.content.clone() else {
            return;
        };
        let ctx = ui.ctx().clone();
        let now = ui.input(|input| input.time);
        let clip = ui.clip_rect();
        if !content.titled() {
            let galley = reading.title_galley(&ctx, preferences, width);
            draw_text(
                ui,
                Id::new("chapter-title"),
                origin + vec2(0.0, TOP),
                galley,
            );
        }
        let count = content.blocks.len();
        let first = reading.tops[..count].partition_point(|top| origin.y + top < clip.top());
        let middle = clip.shrink2(vec2(0.0, clip.height() * 0.35));
        let size = preferences.font_size as f32;
        let mut centred = None;
        for index in first.saturating_sub(1)..count {
            let at = origin + vec2(0.0, reading.tops[index]);
            if at.y > clip.bottom() {
                break;
            }
            let block = &content.blocks[index];
            let job = paragraph(block, preferences, width);
            let mut galley = ui.fonts(|fonts| fonts.layout_job(job));
            let area = Rect::from_min_size(at, galley.size());
            let (moment, words) = &reading.effects[index];
            if centred.is_none() && area.intersects(middle) {
                let moment = moment.filter(|_| preferences.moments);
                let weather = words
                    .first()
                    .map(|word| word.2)
                    .filter(|_| preferences.weather);
                centred = moment.or(weather).map(|effect| (index, effect));
            }

            let follow = &reading.follow;
            let inside =
                |offset: usize| char_index(&block.text, offset.saturating_sub(block.start));
            let length = block.text.chars().count();
            let (start, stop) = (inside(follow.range.0), inside(follow.range.1).min(length));
            let spoken = follow.passage.is_some()
                && follow.range.1 > block.start
                && start < stop
                && preferences.follow != "off";
            if spoken {
                for line in covered(&galley, start, stop) {
                    let line = line.translate(at.to_vec2()).expand2(vec2(2.0, -1.0));
                    let fill = colors().soft;
                    ui.painter().rect_filled(line, CornerRadius::same(4), fill);
                }
            }
            let live = reading
                .lit
                .filter(|lit| lit.0 == index && !words.is_empty());
            let live = live
                .map(|lit| (now - lit.1) as f32)
                .filter(|time| preferences.weather && *time < 4.0 && animated(&ctx));
            if live.is_some() {
                ctx.request_repaint();
            }
            if spoken || live.is_some() {
                let (from, end) = (inside(follow.from), inside(follow.end));
                let time = (now - follow.since) as f32;
                restyle(Arc::make_mut(&mut galley), |letter| {
                    if spoken && (start..stop).contains(&letter) {
                        if letter >= end {
                            return Some(Look {
                                alpha: 0.45,
                                ..Look::PLAIN
                            });
                        }
                        if letter >= from {
                            let order = letter - from;
                            return Some(spoken_look(&preferences.follow_fx, time, order, size));
                        }
                    }
                    let (start, _, effect) = words
                        .iter()
                        .find(|word| (word.0..word.1).contains(&letter))?;
                    Some(weather_look(*effect, live?, letter - start, size))
                });
            }
            draw_text(
                ui,
                Id::new(("paragraph", reading.current, index)),
                at,
                galley,
            );
        }
        if let Some((index, effect)) = centred {
            if reading.lit.is_none_or(|lit| lit.0 != index) {
                reading.lit = Some((index, now));
                self.atmosphere.trigger(&ctx, effect);
            }
        }
    }
}

/// Selectable text; photo themes get a dark halo behind it.
fn draw_text(ui: &mut Ui, id: Id, at: Pos2, galley: Arc<Galley>) {
    let area = Rect::from_min_size(at, galley.size());
    let response = ui.interact(
        area,
        id,
        Sense::click_and_drag() - Sense::focusable_noninteractive(),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, galley.text()));
    if colors().photo {
        let shade = Color32::from_black_alpha(90);
        for offset in [
            vec2(0.0, 1.5),
            vec2(1.2, 0.0),
            vec2(-1.2, 0.0),
            vec2(0.0, -1.0),
        ] {
            let painter = ui.painter();
            painter.galley_with_override_text_color(at + offset, galley.clone(), shade);
        }
    }
    LabelSelectionState::label_text_selection(
        ui,
        &response,
        at,
        galley,
        colors().ink,
        Stroke::NONE,
    );
}

fn progress_text(reading: &Reading) -> String {
    let share = reading.share();
    let book = (reading.current as f32 + share) / reading.titles.len() as f32;
    let left = (reading.words as f32 * (1.0 - share)) as usize;
    let time = match left.div_ceil(WORDS_PER_MINUTE) {
        0 => "Đã hết chương".to_owned(),
        minutes => format!("Còn khoảng {minutes} phút đọc"),
    };
    format!(
        "{:.0}% chương · {:.0}% cả sách · {time}",
        share * 100.0,
        book * 100.0
    )
}

fn seek_bar(ui: &mut Ui, listening: &Listening, status: &Status, width: f32) {
    let place = format!("Đoạn {}/{}", status.index + 1, status.count);
    let clock = |seconds: f64| format!("{}:{:02}", seconds as u64 / 60, seconds as u64 % 60);
    let times = format!("{} / {}", clock(status.time), clock(status.duration));
    ui.label(subtle(&place));
    let room = width - 220.0;
    if status.loading || room < 80.0 {
        return;
    }
    let id = Id::new("seek");
    let actual = status.time / status.duration.max(0.001);
    // The handle stays under the pointer until it is released.
    let mut share = ui.data(|data| data.get_temp(id)).unwrap_or(actual);
    slider_style(ui);
    ui.spacing_mut().slider_width = room;
    let response = ui.add(Slider::new(&mut share, 0.0..=1.0).show_value(false));
    response.widget_info(|| WidgetInfo::slider(true, share, "Vị trí trong đoạn đang nghe"));
    if response.dragged() {
        ui.data_mut(|data| data.insert_temp(id, share));
    } else {
        ui.data_mut(|data| data.remove::<f64>(id));
        if response.changed() || response.drag_stopped() {
            listening.seek(share);
        }
    }
    ui.label(subtle(times));
}

fn chapter_footer(ui: &mut Ui, reading: &Reading, action: &mut Option<Action>) {
    ui.add_space(20.0);
    let width = ui.available_width();
    progress_bar(ui, width, reading.share(), "Đã đọc chương này");
    ui.add_space(8.0);
    ui.label(subtle(progress_text(reading)));
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        let go = |chapter| {
            Some(Action::Go {
                chapter,
                at: 0,
                by_voice: false,
            })
        };
        let previous = reading.current > 0;
        if icon_text(ui, previous, Icon::Back, "Chương trước", Tone::Outline).clicked() {
            *action = go(reading.current - 1);
        }
        let more = reading.current + 1 < reading.titles.len();
        if icon_text(ui, more, Icon::Next, "Chương sau", Tone::Primary).clicked() {
            *action = go(reading.current + 1);
        }
    });
    if reading.book_id().is_some() {
        ui.horizontal_wrapped(|ui| {
            if icon_text(ui, true, Icon::Bookmark, "Lưu dấu trang", Tone::Quiet).clicked() {
                *action = Some(Action::Bookmark);
            }
            let label = format!("{} dấu trang", reading.bookmarks.len());
            if button(ui, true, &label, Tone::Quiet).clicked() {
                *action = Some(Action::Open(Panel::Bookmarks));
            }
        });
    }
}
