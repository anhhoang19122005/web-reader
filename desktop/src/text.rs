//! Text rules shared with the web reader. Offsets are UTF-16 units of the chapter's plain text.

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

/// The text after the passage's first `non_space` non-whitespace units starts at `ms`.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub ms: f64,
    pub non_space: usize,
}

/// Search key without case or Vietnamese diacritics.
pub fn fold(value: &str) -> String {
    value
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| if matches!(c, 'đ' | 'Đ') { 'd' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Index of the character that contains the UTF-16 offset.
pub fn char_index(text: &str, offset: usize) -> usize {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= offset
        })
        .count()
}

pub fn unit_offset(text: &str, index: usize) -> usize {
    text.chars().take(index).map(char::len_utf16).sum()
}

fn unit(text: &[u16], index: usize) -> char {
    text.get(index)
        .and_then(|&unit| char::from_u32(unit.into()))
        .unwrap_or('\u{fffd}')
}

fn is_space(text: &[u16], index: usize) -> bool {
    index >= text.len() || unit(text, index).is_whitespace()
}

/// Stops at the end of the current word, or of the current sentence.
pub fn reveal_stop(text: &[u16], from: usize, limit: usize, sentence: bool) -> usize {
    (from..limit)
        .find(|&end| {
            is_space(text, end)
                && (!sentence
                    || end > 0 && matches!(unit(text, end - 1), '.' | '!' | '?' | '…' | '”' | '"'))
        })
        .unwrap_or(limit.max(from))
}

/// Extra time, in characters, the voice pauses after punctuation and line breaks.
fn weight(text: &[u16], index: usize) -> f64 {
    match unit(text, index) {
        '.' | '!' | '?' | '…' | '\n' => 9.0,
        ',' | ';' | ':' | '—' | '–' => 5.0,
        _ => 1.0,
    }
}

/// Where the text resumes after `count` non-whitespace units and the whitespace after them.
fn non_space_offset(text: &[u16], start: usize, end: usize, mut count: usize) -> usize {
    let mut index = start;
    while index < end && (count > 0 || is_space(text, index)) {
        if !is_space(text, index) {
            count -= 1;
        }
        index += 1;
    }
    index
}

/// Offset spoken after `time` seconds of a passage that covers `start..end`.
pub fn audio_position(
    text: &[u16],
    (start, end): (usize, usize),
    time: f64,
    duration: f64,
    marks: &[Mark],
) -> usize {
    let end = end.min(text.len());
    if duration <= 0.0 || start >= end {
        return start;
    }
    let time = time.clamp(0.0, duration) * 1000.0;
    // Marks pin each part's start exactly; only the time between two marks is estimated.
    let next = marks
        .iter()
        .position(|mark| mark.ms > time)
        .unwrap_or(marks.len());
    let at = |mark: &Mark| (non_space_offset(text, start, end, mark.non_space), mark.ms);
    let (from, from_ms) = next.checked_sub(1).map_or((start, 0.0), |i| at(&marks[i]));
    let (to, to_ms) = marks.get(next).map_or((end, duration * 1000.0), at);
    let total: f64 = (from..to).map(|index| weight(text, index)).sum();
    let mut target = (time - from_ms) / (to_ms - from_ms).max(1.0) * total;
    (from..to)
        .find(|&index| {
            target -= weight(text, index);
            target < 0.0
        })
        .unwrap_or(to)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Thunder,
    Breakthrough,
    Sword,
    Flame,
    Blood,
    Storm,
    Snow,
    Rain,
    Wind,
    Fog,
    Sun,
}

/// Ordered by priority: a tribulation paragraph often also mentions breakthroughs or blood.
const MOMENTS: &[(Effect, &[&str])] = &[
    (
        Effect::Thunder,
        &[
            "lôi kiếp",
            "thiên kiếp",
            "độ kiếp",
            "lôi đình",
            "lôi điện",
            "thiên lôi",
            "tia sét",
            "sấm sét",
            "lôi quang",
        ],
    ),
    (
        Effect::Breakthrough,
        &[
            "đột phá",
            "tấn thăng",
            "tấn giai",
            "phi thăng",
            "ngưng anh",
            "kết anh",
            "ngưng kết kim đan",
            "ngưng kết nguyên anh",
        ],
    ),
    (
        Effect::Sword,
        &[
            "kiếm khí",
            "kiếm quang",
            "kiếm ý",
            "kiếm trận",
            "kiếm mang",
            "vạn kiếm",
        ],
    ),
    (
        Effect::Flame,
        &[
            "hỏa diễm",
            "hoả diễm",
            "liệt hỏa",
            "liệt hoả",
            "chân hỏa",
            "chân hoả",
            "dị hỏa",
            "dị hoả",
            "biển lửa",
            "ngọn lửa",
        ],
    ),
    (
        Effect::Blood,
        &[
            "phun ra một ngụm máu",
            "ngụm máu tươi",
            "máu tươi",
            "sát khí",
            "sát ý",
            "huyết quang",
            "huyết vụ",
        ],
    ),
];

/// "chớp mắt" and "đất sét" are everyday phrases, so lightning only counts in compounds.
const WEATHER: &[(Effect, &[&str])] = &[
    (
        Effect::Storm,
        &[
            "sấm sét",
            "sấm chớp",
            "tia sét",
            "tia chớp",
            "chớp giật",
            "sấm",
            "giông tố",
            "giông",
            "bão tố",
            "bão",
        ],
    ),
    (
        Effect::Snow,
        &["bão tuyết", "tuyết", "sương giá", "băng giá"],
    ),
    (Effect::Rain, &["mưa"]),
    (Effect::Wind, &["cuồng phong", "lốc xoáy", "bão cát", "gió"]),
    (Effect::Fog, &["sương mù", "mây mù", "khói mù", "sương"]),
    (
        Effect::Sun,
        &["mặt trời", "ánh dương", "bình minh", "hoàng hôn", "nắng"],
    ),
];

/// Whole-word match that starts at byte `at`.
fn word_at(text: &str, at: usize, word: &str) -> bool {
    text[at..].strip_prefix(word).is_some_and(|rest| {
        !rest.starts_with(char::is_alphabetic) && !text[..at].ends_with(char::is_alphabetic)
    })
}

pub fn moment(paragraph: &str) -> Option<Effect> {
    let text = paragraph.nfc().collect::<String>().to_lowercase();
    MOMENTS
        .iter()
        .find(|(_, words)| {
            words.iter().any(|word| {
                text.match_indices(word)
                    .any(|(at, _)| word_at(&text, at, word))
            })
        })
        .map(|(effect, _)| *effect)
}

/// Weather words as character ranges, longest match first.
/// shortcut: lowercase only, so names like "Tuyết" never animate but a sentence-initial "Mưa" is missed.
pub fn weather(text: &str) -> Vec<(usize, usize, Effect)> {
    let mut found: Vec<(usize, usize, Effect)> = Vec::new();
    for (index, (at, _)) in text.char_indices().enumerate() {
        if found.last().is_some_and(|last| index < last.1) {
            continue;
        }
        let best = WEATHER
            .iter()
            .flat_map(|(effect, words)| words.iter().map(move |word| (*word, *effect)))
            .filter(|(word, _)| word_at(text, at, word))
            .max_by_key(|(word, _)| word.len());
        if let Some((word, effect)) = best {
            found.push((index, index + word.chars().count(), effect));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn folds_vietnamese() {
        assert_eq!(fold("Đường VỀ Nhà"), "duong ve nha");
    }

    #[test]
    fn maps_utf16_offsets_to_characters() {
        assert_eq!(char_index("a😀b", 3), 2);
        assert_eq!(char_index("a😀b", 99), 3);
        assert_eq!(unit_offset("a😀b", 2), 3);
    }

    #[test]
    fn follows_words_sentences_and_marks() {
        let text = units("Một hai. Ba bốn");
        assert_eq!(reveal_stop(&text, 1, 15, false), 3);
        assert_eq!(reveal_stop(&text, 1, 15, true), 8);
        assert_eq!(audio_position(&text, (0, 15), 0.0, 4.0, &[]), 0);
        assert_eq!(audio_position(&text, (0, 15), 4.0, 4.0, &[]), 15);
        // "Ba" follows seven non-space units and starts at three seconds.
        let marks = [Mark {
            ms: 3000.0,
            non_space: 7,
        }];
        assert_eq!(audio_position(&text, (0, 15), 3.0, 4.0, &marks), 9);
        assert!(audio_position(&text, (0, 15), 2.9, 4.0, &marks) < 9);
    }

    #[test]
    fn finds_whole_words_only() {
        assert_eq!(
            moment("Hắn ĐỘT PHÁ rồi, máu tươi"),
            Some(Effect::Breakthrough)
        );
        assert_eq!(moment("Một ngày bình thường"), None);
        assert_eq!(
            weather("trời mưa, bão tuyết và gióng"),
            [(5, 8, Effect::Rain), (10, 19, Effect::Snow)]
        );
    }
}
