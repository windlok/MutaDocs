//! Metin seçimi durumu.
//!
//! Kullanıcının sayfa üzerindeki metni seçmesini, seçimi genişletmesini ve
//! seçilen metni almasını sağlar. Seçim, Faz 2'nin ürettiği `TextRun` dizisi
//! üzerindeki karakter indisleriyle ifade edilir.

//! Tek bir metin seçimi: bir `TextRun` içindeki karakter aralığı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSelection {
    pub run_index: usize,
    pub start_char: usize,
    pub end_char: usize,
    pub text: String,
}

impl TextSelection {
    pub fn new(run_index: usize, start_char: usize, end_char: usize, text: String) -> Self {
        Self {
            run_index,
            start_char,
            end_char,
            text,
        }
    }

    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Karakter indeksi aralığı (dahil-dışıl).
    pub fn char_range(&self) -> (usize, usize) {
        (self.start_char, self.end_char)
    }
}

/// Seçim durumu yöneticisi.
#[derive(Debug, Clone, Default)]
pub struct SelectionState {
    pub selections: Vec<TextSelection>,
    pub active: Option<TextSelection>,
    pub start_point: Option<(f64, f64)>,
    pub current_point: Option<(f64, f64)>,
}

impl SelectionState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Yeni bir seçim başlatır.
    pub fn start_selection(&mut self, run_index: usize, char_index: usize, point: (f64, f64)) {
        self.start_point = Some(point);
        self.current_point = Some(point);
        self.active = Some(TextSelection::new(
            run_index,
            char_index,
            char_index,
            String::new(),
        ));
    }

    /// Seçimi genişletir (sürükleme sırasında).
    pub fn update_selection(&mut self, run_index: usize, char_index: usize, point: (f64, f64)) {
        self.current_point = Some(point);
        if let Some(ref mut sel) = self.active {
            sel.run_index = run_index;
            // Karakter aralığını normalize et: başlangıç/bitiş sıralı olsun.
            let start = sel.start_char.min(char_index);
            let end = sel.start_char.max(char_index);
            sel.start_char = start;
            sel.end_char = end;
            sel.text = String::new(); // hit_test ile doldurulur
        }
    }

    /// Seçimi tamamlar ve kalıcı listeye ekler.
    pub fn finish_selection(&mut self, text: String) {
        if let Some(sel) = self.active.take() {
            let mut finished = sel;
            finished.text = text;
            self.selections.push(finished);
        }
        self.current_point = None;
    }

    /// Tüm seçimi temizler.
    pub fn clear(&mut self) {
        self.selections.clear();
        self.active = None;
        self.start_point = None;
        self.current_point = None;
    }

    /// Sürükleme sırasındaki aktif (henüz tamamlanmamış) seçimi döndürür.
    pub fn active_selection(&self) -> Option<&TextSelection> {
        self.active.as_ref()
    }

    /// Tüm seçilmiş metni birleştirir.
    pub fn selected_text(&self) -> String {
        let mut out = String::new();
        for sel in &self.selections {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&sel.text);
        }
        if let Some(active) = &self.active {
            if !active.text.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&active.text);
            }
        }
        out
    }

    /// Seçim sayısı.
    pub fn selection_count(&self) -> usize {
        self.selections.len()
    }

    /// Bir nokta mevcut bir seçimin içinde mi?
    pub fn point_in_selection(&self, point: (f64, f64)) -> bool {
        // Basit sürükleme ipucu: başlangıç ve mevcut nokta arasındaki kare içinde.
        if let (Some(start), Some(current)) = (self.start_point, self.current_point) {
            let x0 = start.0.min(current.0);
            let x1 = start.0.max(current.0);
            let y0 = start.1.min(current.1);
            let y1 = start.1.max(current.1);
            return point.0 >= x0 && point.0 <= x1 && point.1 >= y0 && point.1 <= y1;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_update_finish_selection() {
        let mut state = SelectionState::new();
        state.start_selection(0, 0, (10.0, 20.0));
        state.update_selection(0, 3, (30.0, 20.0));
        state.finish_selection("abc".into());

        assert_eq!(state.selection_count(), 1);
        let sel = &state.selections[0];
        assert_eq!(sel.run_index, 0);
        assert_eq!(sel.char_range(), (0, 3));
        assert_eq!(sel.text, "abc");
        assert!(state.active_selection().is_none());
    }

    #[test]
    fn selection_normalizes_order() {
        let mut state = SelectionState::new();
        state.start_selection(0, 5, (50.0, 20.0));
        state.update_selection(0, 2, (20.0, 20.0));
        let sel = state.active_selection().unwrap();
        assert_eq!(sel.char_range(), (2, 5));
    }

    #[test]
    fn selected_text_joins_multiple() {
        let mut state = SelectionState::new();
        state.start_selection(0, 0, (0.0, 0.0));
        state.finish_selection("bir".into());
        state.start_selection(1, 0, (0.0, 20.0));
        state.finish_selection("iki".into());

        assert_eq!(state.selected_text(), "bir\niki");
    }

    #[test]
    fn clear_removes_all() {
        let mut state = SelectionState::new();
        state.start_selection(0, 0, (0.0, 0.0));
        state.finish_selection("x".into());
        state.clear();
        assert_eq!(state.selection_count(), 0);
        assert!(state.active_selection().is_none());
        assert!(state.selected_text().is_empty());
    }
}
