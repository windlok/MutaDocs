//! Birleşik PDF görüntüleyici.
//!
//! `Viewer`, şunları tek bir nesne altında birleştirir:
//! - `Document` (PDF dosya yapısı ve nesne erişimi)
//! - `RenderEngine` (display list → render hedefi)
//! - `TileCache` (zoomlu görünüm önbelleği)
//! - `SelectionState` (metin seçimi)
//! - `Vec<Annotation>` (sayfa üzerindeki açıklamalar)
//!
//! `load_pdf` belgeyi yüklerken her sayfanın içerik akışını yorumlar ve
//! görüntüleme listesini oluşturur; `set_page_display` elle bir görüntüleme
//! listesi yerleştirmek isteyen çağrıcılar içindir.

use crate::cache::{TileCache, TileKey};
use crate::content::color::Color;
use crate::content::path::Path;
use crate::content::state::{BlendMode, StrokeStyle};
use crate::content::text::TextRun;
use crate::content::{DisplayItem, DisplayList};
use crate::document::Document;
use crate::error::Result;
use crate::interaction::{
    hit_text, selection_text, Annotation, AnnotationId, AnnotationType, Rect, SelectionState,
};
use crate::render::engine::{DocumentRenderer, RenderEngine};
use crate::render::target::TestRenderTarget;
use std::collections::BTreeMap;

/// Bir sayfa için önceden hesaplanmış render verisi.
#[derive(Debug, Clone, Default)]
pub struct PageView {
    pub page_number: u32,
    pub media_box: [f64; 4],
    pub display: DisplayList,
    pub annotations: Vec<Annotation>,
}

impl PageView {
    /// DisplayList'e mutable erişim.
    pub fn display_mut(&mut self) -> &mut DisplayList {
        &mut self.display
    }

    /// Sayfadaki tüm metin runlarını toplar.
    pub fn text_runs(&self) -> Vec<TextRun> {
        let mut runs = Vec::new();
        for item in &self.display.items {
            if let crate::content::DisplayItem::Text { run } = item {
                runs.push(run.clone());
            }
        }
        runs
    }
}

/// Birleşik PDF görüntüleyici.
pub struct Viewer {
    document: Option<Document>,
    pages: BTreeMap<u32, PageView>,
    _render_engine: RenderEngine<'static, TestRenderTarget>,
    tile_cache: TileCache,
    selection: SelectionState,
    zoom: f64,
    pan_x: f64,
    pan_y: f64,
    viewport: [f32; 2],
    annotations: BTreeMap<u32, Vec<Annotation>>,
}

impl Viewer {
    /// Boş bir görüntüleyici oluşturur.
    pub fn new() -> Self {
        Self {
            document: None,
            pages: BTreeMap::new(),
            _render_engine: RenderEngine::for_test(),
            tile_cache: TileCache::new(64),
            selection: SelectionState::new(),
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            viewport: [800.0, 600.0],
            annotations: BTreeMap::new(),
        }
    }

    /// PDF baytlarını yükler ve katalog/sayfa ağacını çözer.
    pub fn load_pdf(&mut self, data: Vec<u8>) -> Result<()> {
        let mut doc = Document::load(data)?;
        let pages = doc.pages()?;
        let mut renderer = DocumentRenderer::for_test();
        let displays = renderer.render_all(&mut doc, &pages, self.viewport)?;
        let mut page_views = BTreeMap::new();
        let mut annotations_by_page = BTreeMap::new();
        for (i, page) in pages.iter().enumerate() {
            let annotations = doc.annotations_for_page(page)?;
            annotations_by_page.insert(i as u32, annotations.clone());
            page_views.insert(
                i as u32,
                PageView {
                    page_number: i as u32,
                    media_box: page.media_box,
                    display: displays.get(i).cloned().unwrap_or_default(),
                    annotations,
                },
            );
        }
        self.document = Some(doc);
        self.pages = page_views;
        self.annotations = annotations_by_page;
        self.tile_cache.clear();
        self.selection.clear();
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        Ok(())
    }

    /// Yüklü belgeye erişim.
    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    /// Sayfa sayısı.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Sayfanın medya kutusu (`/MediaBox`).
    ///
    /// WebGL gibi harici hedeflere çizerken sayfa dönüşümü için gerekir.
    pub fn page_media_box(&self, page_number: u32) -> Option<[f64; 4]> {
        self.pages.get(&page_number).map(|page| page.media_box)
    }

    /// Geçerli viewport boyutunu döndürür.
    pub fn viewport(&self) -> [f32; 2] {
        self.viewport
    }

    /// Viewport boyutunu ayarlar.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = [width, height];
    }

    /// Zoom oranını döndürür (1.0 = %100).
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Zoom oranını ayarlar ve tile önbelleğini geçersiz kılar.
    pub fn set_zoom(&mut self, zoom: f64) {
        self.zoom = zoom.clamp(0.1, 10.0);
        self.tile_cache.clear();
    }

    /// Zoom oranını artırır/azaltır.
    pub fn zoom_by(&mut self, delta: f64) {
        self.set_zoom(self.zoom + delta);
    }

    /// Kaydırma miktarını döndürür.
    pub fn pan(&self) -> (f64, f64) {
        (self.pan_x, self.pan_y)
    }

    /// Kaydırma yapar.
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        self.pan_x += dx;
        self.pan_y += dy;
        self.tile_cache.clear();
    }

    /// Belirli bir sayfaya `DisplayList` yükler (içerik akışı yorumu dışarıdan
    /// geldiğinde buraya set edilir).
    pub fn set_page_display(&mut self, page_number: u32, display: DisplayList) {
        if let Some(pv) = self.pages.get_mut(&page_number) {
            pv.display = display;
            self.tile_cache.clear();
        }
    }

    /// Belirli bir sayfadaki açıklamaları döndürür.
    pub fn page_annotations(&self, page_number: u32) -> &[Annotation] {
        self.annotations
            .get(&page_number)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Bir sayfaya açıklama ekler.
    pub fn add_annotation(&mut self, page_number: u32, rect: Rect, contents: String) -> Result<()> {
        if !self.pages.contains_key(&page_number) {
            return Err(crate::error::Error::Other(format!(
                "sayfa {} yok",
                page_number
            )));
        }
        let id = AnnotationId {
            obj_num: self.annotations.len() as u32 + 1,
            gen: 0,
        };
        let ann = Annotation::new(
            id,
            AnnotationType::Text {
                rect,
                contents,
                author: None,
                open: false,
            },
        );
        self.annotations
            .entry(page_number)
            .or_default()
            .push(ann.clone());
        if let Some(pv) = self.pages.get_mut(&page_number) {
            pv.annotations.push(ann);
        }
        self.tile_cache.clear();
        Ok(())
    }

    /// Belirli bir sayfayı render eder ve `DisplayList` referansı döndürür.
    ///
    /// Tile önbelleği kullanılır; aynı sayfa/zoom daha önce render
    /// edilmişse önbellekten alınır. Çalışma zamanında eklenen açıklamalar
    /// (görünüm akışı olmayanlar) için basit bir dikdörtgen çerçevesi üretilir;
    /// PDF'den gelen görünüm akışları `load_pdf` sırasında zaten işlenmiştir.
    pub fn render_page(&mut self, page_number: u32) -> Result<&DisplayList> {
        let key = TileKey::new(page_number, 0, 0, self.zoom as u32);
        if self.tile_cache.get(&key).is_none() {
            let pv = self
                .pages
                .get(&page_number)
                .ok_or_else(|| crate::error::Error::Other(format!("sayfa {page_number} yok")))?;
            let mut display = pv.display.clone();
            for annotation in &pv.annotations {
                display.items.extend(annotation_display_items(annotation));
            }
            self.tile_cache.insert(key, display);
        }
        self.tile_cache
            .get(&key)
            .ok_or_else(|| crate::error::Error::Other(format!("sayfa {page_number} yok")))
    }

    /// Fare konumunda metin seçimi başlatır.
    pub fn select_text_at(&mut self, page_number: u32, x: f64, y: f64) -> Result<()> {
        let pv = self
            .pages
            .get(&page_number)
            .ok_or_else(|| crate::error::Error::Other(format!("sayfa {} yok", page_number)))?;
        if let Some((run_idx, char_idx)) = hit_text(&pv.text_runs(), x, y) {
            self.selection.start_selection(run_idx, char_idx, (x, y));
        }
        Ok(())
    }

    /// Seçimi genişletir.
    pub fn extend_selection(&mut self, page_number: u32, x: f64, y: f64) -> Result<()> {
        let pv = self
            .pages
            .get(&page_number)
            .ok_or_else(|| crate::error::Error::Other(format!("sayfa {} yok", page_number)))?;
        if let Some((run_idx, char_idx)) = hit_text(&pv.text_runs(), x, y) {
            self.selection.update_selection(run_idx, char_idx, (x, y));
        }
        Ok(())
    }

    /// Seçimi tamamlar ve metni döndürür.
    pub fn finish_selection(&mut self, page_number: u32) -> Result<String> {
        let pv = self
            .pages
            .get(&page_number)
            .ok_or_else(|| crate::error::Error::Other(format!("sayfa {} yok", page_number)))?;
        let active = self.selection.active_selection();
        let text = selection_text(
            &pv.text_runs(),
            active.map(|s| s.run_index).unwrap_or(0),
            active.map(|s| s.start_char).unwrap_or(0),
            active.map(|s| s.end_char + 1).unwrap_or(0),
        );
        self.selection.finish_selection(text.unwrap_or_default());
        Ok(self.selection.selected_text())
    }

    /// Seçili metni döndürür.
    pub fn selected_text(&self) -> String {
        self.selection.selected_text()
    }

    /// Seçimi temizler.
    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    /// Tile önbelleği istatistikleri.
    pub fn cache_stats(&self) -> (usize, usize) {
        (self.tile_cache.len(), self.tile_cache.capacity())
    }
}

/// Görünüm akışı olmayan bir annotation için basit çerçeve çizimi üretir.
///
/// PDF'den gelen annotation'ların çoğu `/AP` görünüm akışı taşır ve bunlar
/// `DocumentRenderer` tarafından zaten genişletilir; burada yalnızca çalışma
/// zamanında eklenen notlar için görsel karşılık oluşturulur.
fn annotation_display_items(annotation: &Annotation) -> Vec<DisplayItem> {
    if annotation.flags.invisible || annotation.flags.hidden || annotation.flags.no_view {
        return Vec::new();
    }
    if annotation.appearance.is_some() {
        return Vec::new();
    }
    let rect = annotation.rect();
    let width = rect.width();
    let height = rect.height();
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let mut path = Path::new();
    path.rect(rect.x0, rect.y0, width, height);
    let color = match annotation.annotation_type {
        AnnotationType::Link { .. } => Color::Rgb(0.0, 0.0, 1.0),
        AnnotationType::Text { .. } => Color::Rgb(1.0, 0.75, 0.0),
        AnnotationType::Ink { .. } => Color::Rgb(0.0, 0.6, 0.0),
        AnnotationType::FreeText { .. } => Color::Rgb(0.8, 0.0, 0.0),
        AnnotationType::Popup { .. } => Color::Rgb(0.5, 0.5, 0.5),
        AnnotationType::Widget { .. } => Color::Rgb(0.2, 0.4, 0.8),
    };
    vec![DisplayItem::StrokePath {
        path,
        color,
        style: StrokeStyle {
            line_width: annotation.border_width.max(0.5),
            ..StrokeStyle::solid()
        },
        alpha: 1.0,
        blend_mode: BlendMode::Normal,
    }]
}

impl Default for Viewer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_new_is_empty() {
        let viewer = Viewer::new();
        assert_eq!(viewer.page_count(), 0);
        assert_eq!(viewer.zoom(), 1.0);
        assert_eq!(viewer.selected_text(), "");
    }

    #[test]
    fn zoom_and_pan() {
        let mut viewer = Viewer::new();
        viewer.set_zoom(2.0);
        assert!((viewer.zoom() - 2.0).abs() < 1e-9);
        viewer.pan_by(10.0, -5.0);
        assert_eq!(viewer.pan(), (10.0, -5.0));
    }

    #[test]
    fn zoom_clamped() {
        let mut viewer = Viewer::new();
        viewer.set_zoom(100.0);
        assert!((viewer.zoom() - 10.0).abs() < 1e-9);
        viewer.set_zoom(0.001);
        assert!((viewer.zoom() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn add_annotation() {
        let mut viewer = Viewer::new();
        viewer.pages.insert(
            0,
            PageView {
                page_number: 0,
                media_box: [0.0, 0.0, 612.0, 792.0],
                display: DisplayList::new(),
                annotations: Vec::new(),
            },
        );
        assert!(viewer
            .add_annotation(0, Rect::new(10.0, 10.0, 100.0, 50.0), "not".into())
            .is_ok());
        assert_eq!(viewer.page_annotations(0).len(), 1);
    }

    #[test]
    fn render_page_includes_runtime_annotation() {
        let mut viewer = Viewer::new();
        viewer.pages.insert(
            0,
            PageView {
                page_number: 0,
                media_box: [0.0, 0.0, 612.0, 792.0],
                display: DisplayList::new(),
                annotations: Vec::new(),
            },
        );
        assert!(viewer.render_page(0).unwrap().items.is_empty());
        viewer
            .add_annotation(0, Rect::new(10.0, 10.0, 100.0, 50.0), "not".into())
            .unwrap();
        let display = viewer.render_page(0).unwrap();
        assert_eq!(display.items.len(), 1);
        assert!(matches!(display.items[0], DisplayItem::StrokePath { .. }));
    }

    #[test]
    fn render_page_returns_display() {
        let mut viewer = Viewer::new();
        // Sayfa yokken hata beklenir
        assert!(viewer.render_page(0).is_err());

        viewer.pages.insert(
            0,
            PageView {
                page_number: 0,
                media_box: [0.0, 0.0, 612.0, 792.0],
                display: DisplayList::new(),
                annotations: Vec::new(),
            },
        );
        assert!(viewer.render_page(0).is_ok());
    }

    #[test]
    fn text_selection_flow() {
        let mut viewer = Viewer::new();
        viewer.pages.insert(
            0,
            PageView {
                page_number: 0,
                media_box: [0.0, 0.0, 612.0, 792.0],
                display: DisplayList::new(),
                annotations: Vec::new(),
            },
        );
        // Boş display'de hit yok
        assert!(viewer.select_text_at(0, 10.0, 10.0).is_ok());
        assert_eq!(viewer.selected_text(), "");
    }

    #[test]
    fn tile_cache_stats() {
        let mut viewer = Viewer::new();
        viewer.pages.insert(
            0,
            PageView {
                page_number: 0,
                media_box: [0.0, 0.0, 612.0, 792.0],
                display: DisplayList::new(),
                annotations: Vec::new(),
            },
        );
        assert!(viewer.render_page(0).is_ok());
        assert_eq!(viewer.cache_stats().0, 1);
    }
}
