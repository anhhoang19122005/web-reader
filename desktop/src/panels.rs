//! Side sheets: contents and bookmarks, appearance, and voice settings.

use eframe::egui::{
    pos2, vec2, Align2, Context, CornerRadius, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType,
};

use crate::{
    ambient::Ambient,
    app::ReaderApp,
    atmosphere::contain,
    library::chapter_rows,
    prefs::{tenth, FOLLOW, FOLLOW_FX, FONTS, PRESETS, SCENES, SOUNDS, TEMPLATES, THEMES, WIDTHS},
    theme::{
        bar, button, choice, colors, combo, focus_ring, icon_button, is_photo, palette, row,
        search, sheet, side, slider, subtle, tabs, title, toggle, Icon, Tone,
    },
    tts::has_fixed_pitch,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    Contents,
    /// The bookmark tab of the contents.
    Bookmarks,
    Look,
    Voice,
}

/// Name, speaking rate and pitch.
const VOICE_PRESETS: &[(&str, f64, f64)] = &[
    ("Kể chuyện", 0.95, 0.0),
    ("Nam trầm", 0.9, -10.0),
    ("Nữ êm", 0.95, 5.0),
    ("Huyền ảo", 0.9, -5.0),
    ("Lãng mạn", 0.95, 3.0),
    ("Bí ẩn · Tào Tháo", 0.85, -8.0),
];
const SPEEDS: [f64; 4] = [0.75, 1.0, 1.25, 1.5];
const ROLES: [(&str, &str); 4] = [
    ("", "Tự động"),
    ("male", "Giọng nam"),
    ("female", "Giọng nữ"),
    ("narrator", "Giọng kể"),
];

fn scene_group(index: usize) -> &'static str {
    match index {
        0 => "",
        1..=3 => "Thể loại truyện",
        4..=7 => "Tứ tượng thần thú",
        _ => "Hung thú",
    }
}

fn provider_name(id: &str) -> &str {
    match id {
        "vieneu" => "VieNeu · trên máy này",
        "local" => "Piper · trên máy này",
        "edge" => "Edge-TTS",
        "saydi" => "SaydiVoice",
        "azure" => "Azure Speech",
        "fpt" => "FPT.AI",
        other => other,
    }
}

impl ReaderApp {
    pub fn panels(&mut self, ctx: &Context) {
        if self.panel == Some(Panel::Bookmarks) {
            self.panel = Some(Panel::Contents);
            self.panel_tab[0] = 1;
        }
        let open = self.panel == Some(Panel::Contents);
        let heading = "Mục lục";
        let name = self
            .reading
            .as_ref()
            .map_or("", |reading| &reading.title)
            .to_owned();
        let mut keep = sheet(ctx, "contents", open, heading, &name, |ui| {
            self.contents(ui)
        });
        let open = self.panel == Some(Panel::Look);
        let heading = "Chữ và không gian";
        let status = self.sync_status();
        keep |= sheet(ctx, "look", open, heading, status, |ui| self.look(ui));
        let open = self.panel == Some(Panel::Voice);
        let heading = "Giọng và tốc độ";
        keep |= sheet(ctx, "voice", open, heading, "", |ui| {
            self.voice_settings(ui)
        });
        if !keep {
            self.panel = None;
        }
    }

    fn contents(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(reading) = &mut self.reading else {
            return;
        };
        let count = reading.bookmarks.len();
        let labels = ["Chương".to_owned(), format!("Dấu trang ({count})")];
        tabs(ui, &mut self.panel_tab[0], &labels);
        let mut target = None;
        if self.panel_tab[0] == 0 {
            let width = f32::INFINITY;
            search(ui, &mut reading.query, "Tìm chương theo tên hoặc số", width);
            let titles = reading.titles.iter().map(String::as_str);
            let current = Some(reading.current);
            let focus = std::mem::take(&mut reading.reveal_current)
                .then_some(current)
                .flatten();
            let state = |index| {
                if Some(index) == current {
                    "Đang đọc"
                } else {
                    ""
                }
            };
            target = chapter_rows(ui, titles, &reading.query, current, focus, state)
                .map(|chapter| (chapter, 0));
        } else {
            let mut removed = None;
            if reading.bookmarks.is_empty() {
                ui.label(subtle(if reading.book_id().is_some() {
                    "Chưa có dấu trang. Nhấn B khi đọc để lưu chỗ đang xem."
                } else {
                    "Dấu trang chỉ dùng cho sách trong thư viện."
                }));
            }
            for (index, bookmark) in reading.bookmarks.iter().enumerate() {
                let rect = bar(ui, 58.0);
                let mut area = rect;
                area.set_right(rect.right() - 44.0);
                let text = match bookmark.note.as_deref() {
                    Some(note) if !note.is_empty() => note,
                    _ => &bookmark.excerpt,
                };
                let id = Id::new(("bookmark", &bookmark.id));
                if row(
                    ui,
                    id,
                    area,
                    false,
                    text.trim(),
                    &bookmark.chapter_title,
                    "",
                ) {
                    let chapter = reading.chapter_index(&bookmark.chapter_id);
                    target = chapter.map(|chapter| (chapter, bookmark.character_position));
                }
                let mut right = side(ui, rect, &bookmark.id, true);
                let label = "Xóa dấu trang";
                if icon_button(&mut right, true, Icon::Trash, label, Tone::Quiet).clicked() {
                    removed = Some(index);
                }
            }
            let book = reading.book_id().map(str::to_owned);
            if let (Some(index), Some(book), Some(client)) = (removed, book, self.client.clone()) {
                let bookmark = reading.bookmarks.remove(index);
                self.run(
                    &ctx,
                    move || client.delete_bookmark(&book, &bookmark.id),
                    |app, ctx, result| {
                        if let Err(error) = result {
                            app.fail(error.message);
                            app.load_bookmarks(ctx);
                        }
                    },
                );
            }
        }
        if let Some((chapter, at)) = target {
            self.panel = None;
            self.jump_to(&ctx, chapter, at);
        }
    }

    fn look(&mut self, ui: &mut Ui) {
        let labels = ["Chữ".to_owned(), "Giao diện".to_owned()];
        tabs(ui, &mut self.panel_tab[1], &labels);
        if self.panel_tab[1] == 0 {
            self.typography(ui);
        } else {
            self.appearance(ui);
        }
        ui.add_space(24.0);
    }

    fn typography(&mut self, ui: &mut Ui) {
        let preferences = &mut self.preferences;
        ui.label(title("Mẫu chữ", 18.0));
        for (index, (name, preset)) in PRESETS.iter().enumerate() {
            let rect = bar(ui, 54.0);
            let (_, font, size, line_height, width) = *preset;
            let selected = preferences.typography() == (font, size, line_height, width);
            let id = ui.id().with(("preset", index));
            if row(ui, id, rect, selected, name, preset.0, "") {
                preferences.set_typography(*preset);
            }
        }
        ui.add_space(12.0);
        let fonts = FONTS.iter().map(|(id, name)| (*id, *name, ""));
        if let Some(font) = combo(ui, true, "Phông chữ", &preferences.font, fonts) {
            preferences.font = font;
        }
        ui.add_space(8.0);
        let mut size = f64::from(preferences.font_size);
        let shown = format!("{size:.0} px");
        slider(ui, true, "Cỡ chữ", &shown, &mut size, 16.0..=28.0, 1.0);
        preferences.font_size = size.round() as u32;
        let shown = format!("{:.1}", preferences.line_height);
        let mut line_height = preferences.line_height;
        slider(
            ui,
            true,
            "Giãn dòng",
            &shown,
            &mut line_height,
            1.5..=2.2,
            0.1,
        );
        preferences.line_height = tenth(line_height);
        ui.label("Độ rộng cột chữ");
        ui.horizontal(|ui| {
            for (width, name) in WIDTHS.into_iter().zip(["Hẹp", "Vừa", "Rộng"]) {
                if choice(ui, preferences.column_width == width, name).clicked() {
                    preferences.column_width = width;
                }
            }
        });
    }

    fn appearance(&mut self, ui: &mut Ui) {
        ui.label(title("Bộ giao diện", 18.0));
        for (index, (name, theme, typography)) in TEMPLATES.iter().enumerate() {
            let rect = bar(ui, 54.0);
            let (_, font, size, line_height, width) = *typography;
            let selected = self.preferences.theme == *theme
                && self.preferences.typography() == (font, size, line_height, width);
            let id = ui.id().with(("template", index));
            if row(ui, id, rect, selected, name, typography.0, "") {
                self.preferences.theme = (*theme).into();
                self.preferences.set_typography(*typography);
            }
        }
        ui.add_space(12.0);
        ui.label(title("Màu và cảnh nền", 18.0));
        for line in THEMES.chunks(3) {
            let rect = bar(ui, 84.0);
            let width = (rect.width() + 8.0) / 3.0;
            for (index, (id, name)) in line.iter().enumerate() {
                let min = rect.min + vec2(width * index as f32, 0.0);
                let area = Rect::from_min_size(min, vec2(width - 8.0, rect.height()));
                if self.swatch(ui, area, id, name) {
                    self.preferences.theme = (*id).into();
                }
            }
        }
        ui.add_space(12.0);
        self.ambience(ui);
    }

    fn swatch(&mut self, ui: &mut Ui, area: Rect, theme: &str, name: &str) -> bool {
        let id = Id::new(("theme", theme));
        let selected = self.preferences.theme == theme;
        let response = ui.interact(area, id, Sense::click());
        response
            .widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, name));
        let look = palette(theme);
        let painter = ui.painter();
        let radius = CornerRadius::same(12);
        painter.rect_filled(area, radius, look.paper);
        let sample = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - 26.0));
        if is_photo(theme) {
            if let Some(texture) = self.atmosphere.thumbnail(ui.ctx(), theme) {
                contain(ui.painter(), &texture, sample.shrink(6.0));
            }
        } else {
            let font = FontId::new(22.0, crate::theme::display());
            painter.text(sample.center(), Align2::CENTER_CENTER, "Aa", font, look.ink);
            let dot = sample.center() + vec2(26.0, 6.0);
            painter.circle_filled(dot, 4.0, look.accent);
        }
        let label = pos2(area.center().x, area.bottom() - 15.0);
        let font = FontId::proportional(12.5);
        ui.painter()
            .text(label, Align2::CENTER_CENTER, name, font, look.ink);
        let stroke = if selected {
            Stroke::new(2.5_f32, colors().accent)
        } else {
            Stroke::new(1.0_f32, colors().line)
        };
        ui.painter()
            .rect_stroke(area, radius, stroke, StrokeKind::Inside);
        focus_ring(ui, &response, area.expand(1.0));
        response.clicked()
    }

    fn ambience(&mut self, ui: &mut Ui) {
        ui.label(title("Không gian đọc", 18.0));
        let preferences = &mut self.preferences;
        for (value, label) in [
            (&mut preferences.motion, "Ảnh phong cảnh chuyển động"),
            (&mut preferences.leaves, "Lá rơi nhẹ"),
            (&mut preferences.moments, "Hiệu ứng ở đoạn gay cấn"),
            (
                &mut preferences.weather,
                "Chữ chạy khi gặp từ thời tiết (mưa, gió, tuyết…)",
            ),
        ] {
            toggle(ui, value, label);
        }
        ui.add_space(6.0);
        let scenes = SCENES.iter().enumerate();
        let scenes = scenes.map(|(index, (id, name))| (*id, *name, scene_group(index)));
        if let Some(scene) = combo(ui, true, "Nền động", &preferences.scene, scenes) {
            preferences.scene = scene;
        }
        ui.add_space(6.0);
        let groups = |index| {
            if index < 4 {
                "Âm đều"
            } else {
                "Thiên nhiên mô phỏng"
            }
        };
        let sounds = SOUNDS.iter().enumerate();
        let sounds = sounds.map(|(index, (id, name))| (*id, *name, groups(index)));
        if let Some(sound) = combo(ui, true, "Âm nền", &preferences.sound, sounds) {
            preferences.sound = sound;
        }
        let shown = format!("{:.0}%", preferences.ambient_volume * 100.0);
        let volume = &mut preferences.ambient_volume;
        slider(ui, true, "Âm lượng nền", &shown, volume, 0.0..=0.3, 0.01);
        *volume = (*volume * 100.0).round() / 100.0;
        let on = self.ambient.is_some();
        let label = if on {
            "Tắt âm nền"
        } else {
            "Bật âm nền"
        };
        if choice(ui, on, label).clicked() {
            self.ambient = None;
            if !on {
                match Ambient::start(&self.preferences.sound) {
                    Ok(ambient) => self.ambient = Some(ambient),
                    Err(message) => self.fail(message),
                }
            }
        }
        ui.label(subtle(
            "Âm nền phát trong trang đọc và tự nhỏ lại khi có giọng đọc. Khi Windows tắt hiệu ứng chuyển động, các hiệu ứng ở trên cũng tắt.",
        ));
    }

    fn voice_settings(&mut self, ui: &mut Ui) {
        let Some(voice) = self.voice().cloned() else {
            ui.label("Chưa có giọng đọc khả dụng.");
            ui.label(subtle(
                "Hãy mở app bằng mục 8 trong Reader menu để bật giọng trên máy.",
            ));
            if button(ui, true, "Thử lại", Tone::Outline).clicked() {
                self.connect(&ui.ctx().clone());
            }
            return;
        };
        let mut voices: Vec<_> = self
            .voices
            .iter()
            .map(|voice| {
                (
                    voice.id.as_str(),
                    voice.name.as_str(),
                    provider_name(&voice.provider),
                )
            })
            .collect();
        voices.sort_by_key(|voice| voice.2);
        let saved = self.preferences.tts_voice_id.as_deref();
        if saved.is_some_and(|saved| saved != voice.id) {
            ui.label(subtle(
                "Giọng đã lưu hiện không khả dụng, nên đang dùng giọng khác.",
            ));
        }
        if let Some(id) = combo(ui, true, "Giọng đọc", &voice.id, voices.iter().copied()) {
            self.preferences.tts_voice_id = Some(id);
        }

        ui.add_space(8.0);
        let mut dialogue = self.preferences.tts_dialogue.unwrap_or(false);
        let label = "Phân vai hội thoại nam, nữ";
        if toggle(ui, &mut dialogue, label) {
            self.preferences.tts_dialogue = Some(dialogue);
        }
        if dialogue {
            for (label, saved) in [
                ("Giọng nam", &mut self.preferences.tts_male_voice_id),
                ("Giọng nữ", &mut self.preferences.tts_female_voice_id),
            ] {
                let narrator = std::iter::once(("", "Dùng giọng kể", ""));
                let options = narrator.chain(voices.iter().copied());
                let current = saved.as_deref().unwrap_or_default();
                if let Some(id) = combo(ui, true, label, current, options) {
                    *saved = Some(id);
                }
            }
            self.roles(ui);
        }

        ui.add_space(12.0);
        ui.label(title("Nhịp đọc", 18.0));
        ui.label("Phát nhanh hoặc chậm");
        ui.horizontal_wrapped(|ui| {
            for speed in SPEEDS {
                if choice(ui, self.voicing.speed == speed, &format!("{speed}×")).clicked() {
                    self.voicing.speed = speed;
                    if let Some(listening) = &self.listening {
                        listening.set_speed(speed);
                    }
                }
            }
        });
        let shown = format!("{:.0}%", self.voicing.volume * 100.0);
        slider(
            ui,
            true,
            "Âm lượng",
            &shown,
            &mut self.voicing.volume,
            0.0..=1.0,
            0.05,
        );
        if let Some(listening) = &self.listening {
            listening.set_volume(self.voicing.volume as f32);
        }
        let paced = voice.provider != "vieneu";
        let pitched = !has_fixed_pitch(&voice);
        ui.add_enabled_ui(paced || pitched, |ui| {
            ui.label("Kiểu giọng");
            ui.horizontal_wrapped(|ui| {
                for &(name, rate, pitch) in VOICE_PRESETS {
                    let on = (self.voicing.rate, self.voicing.pitch) == (rate, pitch);
                    if choice(ui, on, name).clicked() {
                        (self.voicing.rate, self.voicing.pitch) = (rate, pitch);
                    }
                }
            });
        });
        let unsupported = "Giọng này không hỗ trợ".to_owned();
        let shown = if paced {
            format!("{:.2}×", self.voicing.rate)
        } else {
            unsupported.clone()
        };
        let rate = &mut self.voicing.rate;
        slider(ui, paced, "Tốc độ tạo giọng", &shown, rate, 0.5..=2.0, 0.05);
        let shown = if pitched {
            format!("{:+.0}", self.voicing.pitch)
        } else {
            unsupported
        };
        let pitch = &mut self.voicing.pitch;
        slider(ui, pitched, "Cao độ", &shown, pitch, -20.0..=20.0, 1.0);

        ui.add_space(12.0);
        ui.label(title("Chữ chạy theo giọng", 18.0));
        let preferences = &mut self.preferences;
        let modes = FOLLOW.iter().map(|(id, name)| (*id, *name, ""));
        if let Some(follow) = combo(ui, true, "Cách chạy", &preferences.follow, modes) {
            preferences.follow = follow;
        }
        let by_letter = matches!(preferences.follow.as_str(), "word" | "sentence");
        let effects = FOLLOW_FX.iter().map(|(id, name)| (*id, *name, ""));
        if let Some(fx) = combo(ui, by_letter, "Hiệu ứng", &preferences.follow_fx, effects) {
            preferences.follow_fx = fx;
        }
        let shown = format!("{:+.1} giây", preferences.follow_lead);
        let lead = &mut preferences.follow_lead;
        slider(
            ui,
            by_letter,
            "Lệch nhịp chữ",
            &shown,
            lead,
            -1.0..=1.0,
            0.1,
        );
        *lead = tenth(*lead);
        ui.label(subtle(
            "Âm: chữ chạy sau giọng. Dương: chữ chạy trước giọng.",
        ));
        ui.add_space(24.0);
    }

    /// Lets the reader correct the role that was guessed for each speaker.
    fn roles(&mut self, ui: &mut Ui) {
        let speakers = self
            .listening
            .as_ref()
            .map(|listening| listening.speakers())
            .unwrap_or_default();
        let book = self.reading.as_ref().and_then(|reading| reading.book_id());
        let Some(book) = book.map(str::to_owned) else {
            return;
        };
        ui.add_space(6.0);
        ui.label("Vai của từng nhân vật");
        if speakers.is_empty() {
            ui.label(subtle(
                "Tên nhân vật trong chương sẽ hiện ở đây khi đang nghe.",
            ));
        }
        for speaker in speakers {
            let key = speaker.to_lowercase();
            let mut store = self.store();
            let cast = store.state.cast.entry(book.clone()).or_default();
            let current = cast.get(&key).cloned().unwrap_or_default();
            let roles = ROLES.iter().map(|(id, name)| (*id, *name, ""));
            if let Some(role) = combo(ui, true, &speaker, &current, roles) {
                if role.is_empty() {
                    cast.remove(&key);
                } else {
                    cast.insert(key, role);
                }
                store.save();
            }
        }
    }
}
