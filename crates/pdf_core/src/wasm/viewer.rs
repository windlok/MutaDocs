//! WASM/JavaScript bağlayıcıları.
//!
//! `PdfViewer`, JavaScript'tan erişilebilen görüntüleyici arayüzüdür.
//! Tüm işlemler altta yatan `Viewer` aracılığıyla yürütülür.
//!
//! Hata modeli: hatalar `JsValue` olarak döner ve mesajları korur. `bool`
//! dönüşü yerine `Result` kullanılır; böylece JavaScript tarafında hata
//! ayrıntısı (kod ve mesaj) görülebilir.
//!
//! ```js
//! import init, { PdfViewer } from "./pkg/pdf_core.js";
//! await init();
//! const viewer = new PdfViewer();
//! try {
//!   viewer.load_pdf(new Uint8Array(buffer));
//!   viewer.render_page(0);
//! } catch (e) {
//!   console.error(e.message); // gerçek hata mesajı
//! }
//! ```

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
use wasm_bindgen::prelude::*;

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
use crate::interaction::annotation::Rect;
#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
use crate::viewer::Viewer;
#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
use wasm_bindgen::JsCast;

/// Bir `Result` hatasını JavaScript `Error` nesnesine çevirir.
#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
fn to_js_error(error: crate::error::Error) -> JsValue {
    let message = error.to_string();
    js_sys::Error::new(&message).into()
}

impl Default for PdfViewer {
    fn default() -> Self {
        Self::new()
    }
}

/// JavaScript tarafına açılan PDF görüntüleyici.
#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
#[wasm_bindgen]
pub struct PdfViewer {
    inner: Viewer,
}

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
#[wasm_bindgen]
impl PdfViewer {
    /// Yeni bir görüntüleyici oluşturur.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            inner: Viewer::new(),
        }
    }

    /// PDF baytlarını yükler. Hata durumunda JavaScript `Error` fırlatılır.
    pub fn load_pdf(&mut self, data: &[u8]) -> Result<(), JsValue> {
        self.inner.load_pdf(data.to_vec()).map_err(to_js_error)
    }

    /// Sayfa sayısını döner.
    pub fn page_count(&self) -> usize {
        self.inner.page_count()
    }

    /// Viewport boyutunu ayarlar.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.inner.set_viewport(width, height);
    }

    /// Zoom oranını ayarlar (0.1–10.0).
    pub fn set_zoom(&mut self, zoom: f64) {
        self.inner.set_zoom(zoom);
    }

    /// Zoom oranını değiştirir.
    pub fn zoom_by(&mut self, delta: f64) {
        self.inner.zoom_by(delta);
    }

    /// Mevcut zoom oranını döner.
    pub fn zoom(&self) -> f64 {
        self.inner.zoom()
    }

    /// Kaydırma yapar.
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        self.inner.pan_by(dx, dy);
    }

    /// Kaydırma X koordinatını döner.
    pub fn pan_x(&self) -> f64 {
        self.inner.pan().0
    }

    /// Kaydırma Y koordinatını döner.
    pub fn pan_y(&self) -> f64 {
        self.inner.pan().1
    }

    /// Belirli bir sayfayı render eder.
    ///
    /// Render sonucu (display list) zaten belge yüklenirken üretilmiştir; bu
    /// metot yalnızca belirli sayfanın yeniden hesaplanmasını tetikler.
    pub fn render_page(&mut self, page: u32) -> Result<(), JsValue> {
        self.inner
            .render_page(page)
            .map(|_| ())
            .map_err(to_js_error)
    }

    /// Fare konumunda metin seçimi başlatır.
    pub fn select_text_at(&mut self, page: u32, x: f64, y: f64) -> Result<(), JsValue> {
        self.inner.select_text_at(page, x, y).map_err(to_js_error)
    }

    /// Seçimi genişletir.
    pub fn extend_selection(&mut self, page: u32, x: f64, y: f64) -> Result<(), JsValue> {
        self.inner.extend_selection(page, x, y).map_err(to_js_error)
    }

    /// Seçimi tamamlar ve seçili metni döner.
    pub fn finish_selection(&mut self, page: u32) -> Result<String, JsValue> {
        self.inner.finish_selection(page).map_err(to_js_error)
    }

    /// Seçili metni döner.
    pub fn get_selected_text(&self) -> String {
        self.inner.selected_text()
    }

    /// Seçimi temizler.
    pub fn clear_selection(&mut self) {
        self.inner.clear_selection();
    }

    /// Bir sayfaya açıklama ekler.
    #[allow(clippy::too_many_arguments)]
    pub fn add_annotation(
        &mut self,
        page: u32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        contents: String,
    ) -> Result<(), JsValue> {
        self.inner
            .add_annotation(page, Rect::new(x0, y0, x1, y1), contents)
            .map_err(to_js_error)
    }

    /// Belirli bir sayfadaki açıklama sayısını döner.
    pub fn page_annotations(&self, page: u32) -> usize {
        self.inner.page_annotations(page).len()
    }

    /// Tile önbelleği kullanım istatistikleri (kullanılan, kapasite).
    pub fn cache_used(&self) -> usize {
        self.inner.cache_stats().0
    }

    pub fn cache_capacity(&self) -> usize {
        self.inner.cache_stats().1
    }

    /// Sayfayı WebGL2 destekli bir canvas'a çizer.
    ///
    /// `canvas` üzerinde `webgl2` bağlamı oluşturulur ve sayfanın görüntü
    /// listesi doğrudan GPU'ya çizilir. WebGL kurulumu (shader derleme,
    /// bağlama) başarısız olursa JavaScript `Error` nesnesi fırlatılır;
    /// panik oluşmaz.
    ///
    /// Canvas'ın `stencil` özelliği etkin olmalıdır (kırpma için), ancak
    /// kırpma olmadan da çizim çalışır.
    pub fn render_page_to_canvas(
        &mut self,
        page: u32,
        canvas: web_sys::HtmlCanvasElement,
    ) -> Result<(), JsValue> {
        use crate::document::Page;
        use crate::render::engine::RenderEngine;
        use crate::render::target::WebGLRenderTarget;
        use web_sys::WebGl2RenderingContext;

        let gl = canvas
            .get_context("webgl2")
            .map_err(|_| js_sys::Error::new("webgl2 bağlamı alınamadı"))?
            .ok_or_else(|| js_sys::Error::new("webgl2 bağlamı bulunamadı"))?
            .dyn_into::<WebGl2RenderingContext>()
            .map_err(|_| js_sys::Error::new("webgl2 bağlamı beklenmiyor"))?;

        let target = WebGLRenderTarget::from_context(gl).map_err(to_js_error)?;

        let media_box = self
            .inner
            .page_media_box(page)
            .ok_or_else(|| js_sys::Error::new("sayfa bulunamadı"))?;
        let display = self.inner.render_page(page).map_err(to_js_error)?.clone();
        let viewport = self.inner.viewport();

        let page_info = Page {
            object_number: page,
            generation: 0,
            media_box,
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };

        let mut engine = RenderEngine::new(target);
        engine
            .render_page(&page_info, &display, viewport)
            .map_err(to_js_error)?;
        Ok(())
    }
}
