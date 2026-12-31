//! Reading preferences, with the same keys, limits and names as the web reader.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Ids with their Vietnamese names; ids must match the allow-lists in go-api/preferences.go.
pub type Options = &'static [(&'static str, &'static str)];

pub const THEMES: Options = &[
    ("light", "Sáng"),
    ("sepia", "Giấy"),
    ("dark", "Tối"),
    ("forest", "Rừng"),
    ("ocean", "Biển"),
    ("sakura", "Anh đào"),
    ("sunset", "Hoàng hôn"),
    ("thanhlong", "Thanh Long"),
    ("bachho", "Bạch Hổ"),
    ("chutuoc", "Chu Tước"),
    ("huyenvu", "Huyền Vũ"),
    ("hondon", "Hỗn Độn"),
    ("cungky", "Cùng Kỳ"),
    ("daongot", "Đào Ngột"),
    ("thaothiet", "Thao Thiết"),
    ("rungsuong", "Rừng sương"),
    ("hoguong", "Hồ gương"),
    ("bienbinhminh", "Biển bình minh"),
    ("cucquang", "Cực quang"),
    ("nganha", "Dải Ngân Hà"),
    ("tinhvan", "Tinh vân"),
];
pub const FONTS: Options = &[
    ("sans", "Sans · Arial"),
    ("serif", "Serif · Source Serif 4"),
    ("literata", "Serif · Literata"),
    ("merriweather", "Serif · Merriweather"),
    ("lora", "Serif · Lora"),
    ("noto-serif", "Serif · Noto Serif"),
    ("crimson-pro", "Serif · Crimson Pro"),
    ("be-vietnam-pro", "Sans · Be Vietnam Pro"),
];
pub const SCENES: Options = &[
    ("off", "Tắt"),
    ("tutien", "Tu tiên · linh khí"),
    ("tienhiep", "Tiên hiệp · mây núi"),
    ("huyenhuyen", "Huyền huyễn · tinh tú"),
    ("thanhlong", "Thanh Long · rồng xanh"),
    ("bachho", "Bạch Hổ · hổ trắng"),
    ("chutuoc", "Chu Tước · phượng lửa"),
    ("huyenvu", "Huyền Vũ · quy xà"),
    ("hondon", "Hỗn Độn · hư không"),
    ("cungky", "Cùng Kỳ · bão sét"),
    ("daongot", "Đào Ngột · tro tàn"),
    ("thaothiet", "Thao Thiết · đồng cổ"),
];
pub const FOLLOW: Options = &[
    ("word", "Từng chữ"),
    ("sentence", "Từng câu"),
    ("chunk", "Cả đoạn sáng đều"),
    ("off", "Tắt"),
];
pub const FOLLOW_FX: Options = &[
    ("none", "Không"),
    ("fade", "Hiện mờ dần"),
    ("glow", "Phát sáng"),
    ("rise", "Nổi lên"),
    ("wave", "Sóng chữ"),
    ("ink", "Mực loang"),
];
pub const SOUNDS: Options = &[
    ("brown", "Nhiễu nâu · trầm êm"),
    ("white", "Nhiễu trắng"),
    ("pink", "Nhiễu hồng"),
    ("fan", "Quạt đều"),
    ("rain", "Mưa nhẹ · mô phỏng"),
    ("wind", "Gió nhẹ · mô phỏng"),
    ("waves", "Sóng biển · mô phỏng"),
    ("stream", "Suối chảy · mô phỏng"),
];
pub const WIDTHS: [u32; 3] = [60, 68, 75];

/// Name, description, font, size, line height and column width.
pub type Typography = (&'static str, &'static str, u32, f64, u32);
pub const PRESETS: &[(&str, Typography)] = &[
    (
        "Đọc dài",
        (
            "Literata · 20px · giãn 1.8 · rộng 68",
            "literata",
            20,
            1.8,
            68,
        ),
    ),
    (
        "Điện thoại",
        (
            "Merriweather · 18px · giãn 1.7 · rộng 60",
            "merriweather",
            18,
            1.7,
            60,
        ),
    ),
    (
        "Sách giấy",
        (
            "Crimson Pro · 23px · giãn 1.7 · rộng 68",
            "crimson-pro",
            23,
            1.7,
            68,
        ),
    ),
    (
        "Hiện đại",
        (
            "Be Vietnam Pro · 19px · giãn 1.8 · rộng 68",
            "be-vietnam-pro",
            19,
            1.8,
            68,
        ),
    ),
];
pub const TEMPLATES: &[(&str, &str, Typography)] = &[
    (
        "Tối giản",
        "light",
        (
            "Nền sáng · Be Vietnam Pro · 19px",
            "be-vietnam-pro",
            19,
            1.8,
            68,
        ),
    ),
    (
        "Trang giấy",
        "sepia",
        ("Giấy ấm · Crimson Pro · 23px", "crimson-pro", 23, 1.7, 68),
    ),
    (
        "Rừng đêm",
        "rungsuong",
        ("Ảnh rừng sương · Literata · 20px", "literata", 20, 1.8, 68),
    ),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub theme: String,
    pub font: String,
    pub font_size: u32,
    pub line_height: f64,
    pub column_width: u32,
    pub motion: bool,
    pub leaves: bool,
    pub moments: bool,
    pub weather: bool,
    pub scene: String,
    pub follow: String,
    pub follow_lead: f64,
    pub follow_fx: String,
    pub sound: String,
    pub ambient_volume: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts_voice_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts_dialogue: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts_male_voice_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts_female_voice_id: Option<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "sepia".into(),
            font: "serif".into(),
            font_size: 20,
            line_height: 1.8,
            column_width: 68,
            motion: true,
            leaves: true,
            moments: true,
            weather: true,
            scene: "off".into(),
            follow: "word".into(),
            follow_lead: 0.0,
            follow_fx: "fade".into(),
            sound: "brown".into(),
            ambient_volume: 0.1,
            tts_voice_id: None,
            tts_dialogue: None,
            tts_male_voice_id: None,
            tts_female_voice_id: None,
        }
    }
}

/// Sliders produce noise such as 1.7000000000000002, which the API rejects.
pub fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

impl Preferences {
    fn valid(&self) -> bool {
        let known = |options: Options, id: &str| options.iter().any(|option| option.0 == id);
        let voice = |id: &Option<String>| id.as_ref().is_none_or(|id| id.len() <= 256);
        let is_tenth = |value: f64| (value - tenth(value)).abs() < 1e-9;
        known(THEMES, &self.theme)
            && known(FONTS, &self.font)
            && known(SCENES, &self.scene)
            && known(FOLLOW, &self.follow)
            && known(FOLLOW_FX, &self.follow_fx)
            && known(SOUNDS, &self.sound)
            && (16..=28).contains(&self.font_size)
            && (1.5..=2.2).contains(&self.line_height)
            && is_tenth(self.line_height)
            && WIDTHS.contains(&self.column_width)
            && (-1.0..=1.0).contains(&self.follow_lead)
            && is_tenth(self.follow_lead)
            && (0.0..=0.3).contains(&self.ambient_volume)
            && voice(&self.tts_voice_id)
            && self.tts_voice_id.as_deref() != Some("")
            && voice(&self.tts_male_voice_id)
            && voice(&self.tts_female_voice_id)
    }

    pub fn to_map(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }

    /// Takes each usable field and ignores the rest, so one bad value cannot reset everything.
    pub fn merge(&mut self, values: &Map<String, Value>) {
        for (key, value) in values {
            let mut map = self.to_map();
            map.insert(key.clone(), value.clone());
            if let Ok(next) = serde_json::from_value::<Self>(Value::Object(map)) {
                if next.valid() {
                    *self = next;
                }
            }
        }
    }

    /// Fields that differ from `previous`.
    pub fn changes(&self, previous: &Self) -> Map<String, Value> {
        let previous = previous.to_map();
        self.to_map()
            .into_iter()
            .filter(|(key, value)| previous.get(key) != Some(value))
            .collect()
    }

    pub fn typography(&self) -> (&str, u32, f64, u32) {
        (
            &self.font,
            self.font_size,
            self.line_height,
            self.column_width,
        )
    }

    pub fn set_typography(&mut self, (_, font, size, line_height, width): Typography) {
        self.font = font.into();
        self.font_size = size;
        self.line_height = line_height;
        self.column_width = width;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_valid_fields_and_reports_only_changes() {
        let before = Preferences::default();
        let mut after = before.clone();
        let values = json!({"theme": "ocean", "fontSize": 99, "lineHeight": 1.7,
            "ttsVoiceId": "", "unknown": 1, "motion": "yes", "ttsDialogue": true});
        after.merge(values.as_object().unwrap());
        assert_eq!(
            Value::Object(after.changes(&before)),
            json!({"theme": "ocean", "lineHeight": 1.7, "ttsDialogue": true})
        );
    }

    #[test]
    fn presets_are_valid() {
        let all = PRESETS.iter().map(|preset| preset.1);
        for typography in all.chain(TEMPLATES.iter().map(|template| template.2)) {
            let mut preferences = Preferences::default();
            preferences.set_typography(typography);
            assert!(preferences.valid());
        }
    }
}
