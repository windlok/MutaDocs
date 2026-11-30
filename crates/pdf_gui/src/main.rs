#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use pdf_core::render::engine::{DocumentRenderer, RenderEngine};
use pdf_core::render::raster::SoftwareRasterizer;
use pdf_core::Document;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([800.0, 500.0])
            .with_title("MutaDocs PDF Viewer"),
        ..Default::default()
    };
    eframe::run_native(
        "MutaDocs",
        options,
        Box::new(|cc| Ok(Box::new(PdfGuiApp::new(cc)))),
    )
}

struct PdfGuiApp {
    doc_path: Option<PathBuf>,
    doc_bytes: Option<Vec<u8>>,
    page_count: usize,
    page_index: usize,
    zoom: f32,
    status: String,
    texture: Option<egui::TextureHandle>,
    render_error: Option<String>,
    dirty: bool,
}

impl PdfGuiApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            doc_path: None,
            doc_bytes: None,
            page_count: 0,
            page_index: 0,
            zoom: 1.0,
            status: "PDF açmak için Dosya > Aç kullanın.".to_string(),
            texture: None,
            render_error: None,
            dirty: false,
        }
    }

    fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .pick_file()
        {
            self.open_path(path);
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        // Bellek koruması: dosyayı okumadan önce boyut sınırını denetle.
        match std::fs::metadata(&path) {
            Ok(meta) if meta.len() > Document::MAX_PDF_SIZE as u64 => {
                self.status = format!(
                    "Dosya çok büyük ({} bayt, sınır {} bayt).",
                    meta.len(),
                    Document::MAX_PDF_SIZE
                );
                return;
            }
            Err(e) => {
                self.status = format!("Dosya bilgisi okunamadı: {e}");
                return;
            }
            _ => {}
        }
        match std::fs::read(&path) {
            Ok(bytes) => match Document::from_reader(bytes.as_slice(), "") {
                Ok(mut doc) => match doc.pages() {
                    Ok(pages) => {
                        self.page_count = pages.len();
                        self.page_index = 0;
                        self.doc_path = Some(path.clone());
                        self.doc_bytes = Some(bytes);
                        self.status =
                            format!("Açıldı: {} ({} sayfa)", path.display(), self.page_count);
                        self.render_error = None;
                        self.dirty = true;
                    }
                    Err(e) => {
                        self.status = format!("Sayfalar okunamadı: {e}");
                    }
                },
                Err(e) => {
                    self.status = format!("PDF açılamadı: {e}");
                }
            },
            Err(e) => {
                self.status = format!("Dosya okunamadı: {e}");
            }
        }
    }

    fn ensure_render(&mut self, ctx: &egui::Context) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.texture = None;
        self.render_error = None;
        if self.page_count == 0 {
            return;
        }
        let page_index = self.page_index.min(self.page_count.saturating_sub(1));
        let zoom = self.zoom;
        // Büyük belgelerde her karede tüm baytları klonlamamak için ödünç al.
        let result = match self.doc_bytes.as_deref() {
            Some(bytes) => render_page_png(bytes, page_index, zoom),
            None => return,
        };
        match result {
            Ok((pixels, width, height)) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &pixels);
                self.texture =
                    Some(ctx.load_texture("pdf-page", image, egui::TextureOptions::LINEAR));
                self.status = format!(
                    "Sayfa {}/{} - {}x{}",
                    page_index + 1,
                    self.page_count,
                    width,
                    height
                );
            }
            Err(e) => {
                self.render_error = Some(e.clone());
                self.status = format!("Render hatası: {e}");
            }
        }
    }
}

fn render_page_png(
    bytes: &[u8],
    page_index: usize,
    zoom: f32,
) -> Result<(Vec<u8>, usize, usize), String> {
    /// Tek karede çizilecek azami piksel sayısı (RGBA ~160 MB üst sınır).
    const MAX_RENDER_PIXELS: u64 = 40_000_000;
    /// Tek eksende azami piksel boyutu.
    const MAX_DIM: u64 = 16_384;

    let mut document = Document::from_reader(bytes, "").map_err(|e| e.to_string())?;
    let pages = document.pages().map_err(|e| e.to_string())?;
    let page = pages.get(page_index).ok_or("Sayfa bulunamadı")?;
    let base_w = (page.media_box[2] - page.media_box[0]).max(1.0);
    let base_h = (page.media_box[3] - page.media_box[1]).max(1.0);
    let scale = (zoom.max(0.1) as f64) * 1.5; // 1.5 = ~108dpi taban
    let mut width = (base_w * scale).round().max(1.0) as u64;
    let mut height = (base_h * scale).round().max(1.0) as u64;

    // Bellek koruması: aşırı büyük sayfa/zoom kombinasyonlarını küçült.
    width = width.min(MAX_DIM);
    height = height.min(MAX_DIM);
    let pixels = width.saturating_mul(height);
    if pixels > MAX_RENDER_PIXELS {
        let factor = (MAX_RENDER_PIXELS as f64 / pixels as f64).sqrt();
        width = ((width as f64 * factor).round() as u64).max(1);
        height = ((height as f64 * factor).round() as u64).max(1);
    }
    let width = width as usize;
    let height = height as usize;

    let viewport = [width as f32, height as f32];
    let mut renderer = DocumentRenderer::for_test();
    let display = renderer
        .interpret_page(&mut document, page, viewport)
        .map_err(|e| e.to_string())?;
    let mut engine = RenderEngine::new(SoftwareRasterizer::new(width, height));
    engine
        .render_page(page, &display, viewport)
        .map_err(|e| e.to_string())?;
    Ok((engine.target().pixels().to_vec(), width, height))
}

impl eframe::App for PdfGuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("Dosya", |ui| {
                    if ui.button("Aç...").clicked() {
                        self.open_dialog();
                        ui.close_menu();
                    }
                    if ui.button("Çıkış").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.separator();
                let prev_enabled = self.page_index > 0;
                if ui
                    .add_enabled(prev_enabled, egui::Button::new("◀"))
                    .clicked()
                {
                    self.page_index -= 1;
                    self.dirty = true;
                }
                ui.label(format!(
                    "{}/{}",
                    if self.page_count == 0 {
                        0
                    } else {
                        self.page_index + 1
                    },
                    self.page_count
                ));
                let next_enabled = self.page_count > 0 && self.page_index + 1 < self.page_count;
                if ui
                    .add_enabled(next_enabled, egui::Button::new("▶"))
                    .clicked()
                {
                    self.page_index += 1;
                    self.dirty = true;
                }
                ui.separator();
                if ui.button("-").clicked() {
                    self.zoom = (self.zoom - 0.1).max(0.25);
                    self.dirty = true;
                }
                ui.label(format!("{:.0}%", self.zoom * 100.0));
                if ui.button("+").clicked() {
                    self.zoom = (self.zoom + 0.1).min(5.0);
                    self.dirty = true;
                }
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status);
                if let Some(err) = &self.render_error {
                    ui.colored_label(egui::Color32::RED, err);
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            self.ensure_render(ctx);
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if let Some(tex) = &self.texture {
                        let size = tex.size_vec2();
                        ui.image((tex.id(), size));
                    } else if self.doc_bytes.is_none() {
                        ui.centered_and_justified(|ui| {
                            ui.label("Bir PDF dosyası açın.");
                        });
                    }
                });
        });
    }
}
