//! Hit test: koordinat → annotation veya metin karakteri eşleme.
//!
//! Fare/parmak konumunu alıp, üzerinde işlem yapılacak annotation'ı veya
//! metin karakterini bulur. Faz 5 etkileşim katmanının temelidir.

use crate::content::text::{TextChar, TextRun};
use crate::interaction::annotation::Annotation;

/// Annotation'ın sınırlayıcı kutusu içinde nokta varsa indeksini döndürür.
pub fn hit_annotation(annotations: &[Annotation], x: f64, y: f64) -> Option<usize> {
    for (i, ann) in annotations.iter().enumerate() {
        let rect = ann.rect();
        if rect.contains(x, y) {
            return Some(i);
        }
    }
    None
}

/// Metin karakteri dikdörtgeni: karakterin görünüm kutu estimated'i.
fn char_bounds(ch: &TextChar, font_size: f64) -> (f64, f64, f64, f64) {
    // Karakter kutu: x,y sol-alt; genişlik advance, yükseklik font_size.
    let w = ch.advance.max(font_size * 0.5);
    (ch.x, ch.y, ch.x + w, ch.y + font_size)
}

/// Noktaya en yakın metin karakterini bulur.
///
/// `(run_index, char_index)` döndürür. Nokta hiçbir karakter kutusunda
/// değilsen de mesafeye göre en yakın olanı döner; boşsa `None`.
pub fn hit_text(text_runs: &[TextRun], x: f64, y: f64) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, f64)> = None;

    for (run_idx, run) in text_runs.iter().enumerate() {
        for (char_idx, ch) in run.chars.iter().enumerate() {
            let (cx0, cy0, cx1, cy1) = char_bounds(ch, run.font_size);
            let inside = x >= cx0 && x <= cx1 && y >= cy0 && y <= cy1;
            let dist = if inside {
                0.0
            } else {
                // Merkez noktaya Öklid mesafesi.
                let cx = (cx0 + cx1) / 2.0;
                let cy = (cy0 + cy1) / 2.0;
                ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()
            };
            if dist < 1e-9 || best.as_ref().is_none_or(|b| dist < b.2) {
                best = Some((run_idx, char_idx, dist));
            }
        }
    }

    best.map(|(r, c, _)| (r, c))
}

/// Noktanın hangi karakter kutusunda tam olarak bulunduğunu döndürür
/// (yaklaşık değil, kesin içerim).
pub fn hit_text_exact(text_runs: &[TextRun], x: f64, y: f64) -> Option<(usize, usize)> {
    for (run_idx, run) in text_runs.iter().enumerate() {
        for (char_idx, ch) in run.chars.iter().enumerate() {
            let (cx0, cy0, cx1, cy1) = char_bounds(ch, run.font_size);
            if x >= cx0 && x <= cx1 && y >= cy0 && y <= cy1 {
                return Some((run_idx, char_idx));
            }
        }
    }
    None
}

/// Seçim aralığı (başlangıç, bitiş) için metni çıkarır.
pub fn selection_text(
    text_runs: &[TextRun],
    run_index: usize,
    start_char: usize,
    end_char: usize,
) -> Option<String> {
    let run = text_runs.get(run_index)?;
    let chars = &run.chars;
    if start_char >= chars.len() || end_char > chars.len() || start_char >= end_char {
        return None;
    }
    let mut out = String::new();
    for ch in &chars[start_char..end_char] {
        out.push(std::char::from_u32(ch.code)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::text::{TextChar, TextRenderingMode};

    fn make_run(chars: Vec<TextChar>) -> TextRun {
        TextRun {
            font_name: "F1".into(),
            font_size: 12.0,
            rendering_mode: TextRenderingMode::Fill,
            chars,
        }
    }

    #[test]
    fn hits_annotation_inside_rect() {
        let ann = crate::interaction::annotation::Annotation::new(
            crate::interaction::annotation::AnnotationId { obj_num: 1, gen: 0 },
            crate::interaction::annotation::AnnotationType::Text {
                rect: crate::interaction::annotation::Rect::new(0.0, 0.0, 100.0, 50.0),
                contents: "hi".into(),
                author: None,
                open: false,
            },
        );
        let anns = vec![ann];
        assert_eq!(hit_annotation(&anns, 50.0, 25.0), Some(0));
        assert_eq!(hit_annotation(&anns, 200.0, 25.0), None);
    }

    #[test]
    fn hits_text_character() {
        let run = make_run(vec![
            TextChar {
                code: 0x41,
                x: 0.0,
                y: 0.0,
                advance: 6.0,
                width: 500.0,
                outline: None,
                ..Default::default()
            },
            TextChar {
                code: 0x42,
                x: 6.0,
                y: 0.0,
                advance: 6.0,
                width: 500.0,
                outline: None,
                ..Default::default()
            },
        ]);
        let runs = vec![run];
        // 'A' merkezi yaklaşık (3.0, 6.0)
        let hit = hit_text_exact(&runs, 3.0, 6.0);
        assert_eq!(hit, Some((0, 0)));
    }

    #[test]
    fn hit_text_nearest_when_outside() {
        let run = make_run(vec![TextChar {
            code: 0x41,
            x: 0.0,
            y: 0.0,
            advance: 10.0,
            width: 500.0,
            outline: None,
            ..Default::default()
        }]);
        let runs = vec![run];
        // Karakter kutusu dışında ama yakın bir nokta
        let hit = hit_text(&runs, 15.0, 5.0);
        assert_eq!(hit, Some((0, 0)));
    }

    #[test]
    fn selection_text_extraction() {
        let run = make_run(vec![
            TextChar {
                code: 0x41,
                x: 0.0,
                y: 0.0,
                advance: 6.0,
                width: 500.0,
                outline: None,
                ..Default::default()
            },
            TextChar {
                code: 0x42,
                x: 6.0,
                y: 0.0,
                advance: 6.0,
                width: 500.0,
                outline: None,
                ..Default::default()
            },
            TextChar {
                code: 0x43,
                x: 12.0,
                y: 0.0,
                advance: 6.0,
                width: 500.0,
                outline: None,
                ..Default::default()
            },
        ]);
        let runs = vec![run];
        let text = selection_text(&runs, 0, 0, 2).unwrap();
        assert_eq!(text, "AB");
    }

    #[test]
    fn no_hit_on_empty_runs() {
        let runs: Vec<TextRun> = vec![];
        assert_eq!(hit_text(&runs, 0.0, 0.0), None);
        assert_eq!(hit_text_exact(&runs, 0.0, 0.0), None);
    }
}
