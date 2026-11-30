//! Render motoru: DisplayList'i RenderTarget üzerinden çizer.
//!
//! Faz 2'nin ürettiği `DisplayList` (FillPath/StrokePath/ClipPath/Text/XObject)
//! içeriğini alır, her öğeyi `Geometry` ile eşleştirir ve `RenderTarget`
//! aracılığıyla çizer.
//!
//! Bu aşamada:
//! - Dolgu/anahat yolları üçgen şiridine dönüştürülüp çizilir.
//! - Kırpma yolları (`W`/`W*`) üçgenlere dönüştürülür ve sonraki çizimler
//!   bu bölgeyle kesişir (Sutherland–Hodgman). Kırpma, grafik durumunun
//!   parçasıdır: `q` ile kaydedilir, `Q` ile geri yüklenir.
//! - Form XObject'leri ve görüntüler genişletilerek çizilir.
//! - Metin, glyph konturları varsa onlardan, yoksa basit quad olarak çizilir.
//! - Gölgeleme (shading) ve gölgeleme/döşeme desenleri gradyan geometrisi
//!   olarak çizilir; kırpma bölgesiyle kesişir.

use crate::content::color::Color as ContentColor;
use crate::content::matrix::Matrix;
use crate::content::resources::Resources;
use crate::content::{ContentInterpreter, DisplayItem, DisplayList};
use crate::document::{Document, Page};
use crate::object::PdfObject;
use crate::render::geometry::{Color, Geometry};
use crate::render::target::{RenderTarget, TestRenderTarget};
use crate::render::transform::{page_to_clip, Mat4};

/// Render motoru.
pub struct RenderEngine<'a, T: RenderTarget> {
    target: T,
    transform: Mat4,
    /// Etkin kırpma bölgesi (sayfa uzayında üçgenler).
    ///
    /// Boş vektör "kırpma yok" anlamına gelir. Dolu olduğunda çizimler bu
    /// üçgenlerle kesişir.
    clip: Vec<[crate::render::geometry::Vertex; 3]>,
    /// Döşeme deseni gibi iç içe çizimler için alpha çarpanı.
    alpha_scale: f64,
    _phantom: std::marker::PhantomData<&'a ()>,
}

impl<'a> RenderEngine<'a, TestRenderTarget> {
    /// Test amaçlı sanal render motoru oluşturur.
    pub fn for_test() -> Self {
        Self::new(TestRenderTarget::new())
    }
}

impl<'a, T: RenderTarget> RenderEngine<'a, T> {
    /// Özel bir render hedefiyle motor oluşturur.
    pub fn new(target: T) -> Self {
        Self {
            target,
            transform: crate::render::transform::IDENTITY,
            clip: Vec::new(),
            alpha_scale: 1.0,
            _phantom: std::marker::PhantomData,
        }
    }

    /// Render hedefine erişim.
    pub fn target(&self) -> &T {
        &self.target
    }

    /// Render hedefine değiştirilebilir erişim.
    pub fn target_mut(&mut self) -> &mut T {
        &mut self.target
    }

    /// Etkin kırpma bölgesi (üçgenler).
    pub fn clip_triangles(&self) -> &[[crate::render::geometry::Vertex; 3]] {
        &self.clip
    }

    /// Etkin kırpma var mı?
    pub fn has_clip(&self) -> bool {
        !self.clip.is_empty()
    }

    /// Bir sayfanın görüntüleme listesini çizer.
    pub fn render_page(
        &mut self,
        page: &Page,
        display: &DisplayList,
        viewport: [f32; 2],
    ) -> Result<(), crate::error::Error> {
        let transform = page_to_clip(
            [
                page.media_box[0],
                page.media_box[1],
                page.media_box[2],
                page.media_box[3],
            ],
            viewport,
            1.0,
        );
        self.target.set_transform(&transform);
        self.target.viewport(viewport[0], viewport[1]);
        self.target.clear(Color::new(1.0, 1.0, 1.0, 1.0));

        // Kırpma bölgesini sıfırla (yeni sayfa)
        self.clip.clear();

        for item in &display.items {
            self.render_item(item)?;
        }
        Ok(())
    }

    /// Tek bir DisplayItem'i çizer.
    fn render_item(&mut self, item: &DisplayItem) -> Result<(), crate::error::Error> {
        match item {
            DisplayItem::FillPath {
                path,
                color,
                winding,
                alpha,
                blend_mode,
            } => {
                self.target.set_blend_mode(*blend_mode);
                let geo = crate::render::geometry::fill_geometry_with_winding(
                    path.segments(),
                    content_color_to_geometry_with_alpha(color.clone(), *alpha),
                    *winding,
                );
                self.draw_geometry(geo, *winding);
            }
            DisplayItem::StrokePath {
                path,
                color,
                style,
                alpha,
                blend_mode,
            } => {
                self.target.set_blend_mode(*blend_mode);
                let geo = crate::render::geometry::stroke_geometry(
                    path.segments(),
                    style.line_width,
                    content_color_to_geometry_with_alpha(color.clone(), *alpha),
                );
                self.draw_geometry(geo, crate::content::state::WindingRule::NonZero);
            }
            DisplayItem::ClipPath { path, winding } => {
                // Yeni kırpma yolu, mevcut kırpma ile kesişim olarak
                // belirlenir (ISO 32000-1, 8.5.3). Kırpma yolunun kendisi
                // çizilmez.
                let geo = crate::render::geometry::fill_geometry_with_winding(
                    path.segments(),
                    Color::black(),
                    *winding,
                );
                let new_clip = crate::render::geometry::triangles_of(&geo);
                self.clip = if self.clip.is_empty() {
                    new_clip
                } else {
                    intersect_clip(&self.clip, &new_clip)
                };
            }
            DisplayItem::RestoreClip { clip } => {
                // `Q` operatörü: kırpma yolu grafik durumunun parçası olduğu
                // için geri yüklenir.
                self.clip = match clip {
                    Some(clip) => {
                        let geo = crate::render::geometry::fill_geometry_with_winding(
                            clip.path.segments(),
                            Color::black(),
                            clip.winding,
                        );
                        crate::render::geometry::triangles_of(&geo)
                    }
                    None => Vec::new(),
                };
            }
            DisplayItem::Text { run } => {
                if run.rendering_mode.fills() {
                    let geo = crate::render::geometry::text_geometry(run, Color::black());
                    self.draw_geometry(geo, crate::content::state::WindingRule::NonZero);
                }
                if run.rendering_mode.strokes() {
                    let geo =
                        crate::render::geometry::text_stroke_geometry(run, Color::black(), 1.0);
                    self.draw_geometry(geo, crate::content::state::WindingRule::NonZero);
                }
                if run.rendering_mode.clips() {
                    // Metin kırpma modu (`Tr 7`): kırpma bölgesi metnin
                    // konturuyla sınırlanır.
                    let geo = crate::render::geometry::text_clip_geometry(run);
                    let new_clip = crate::render::geometry::triangles_of(&geo);
                    self.clip = if self.clip.is_empty() {
                        new_clip
                    } else {
                        intersect_clip(&self.clip, &new_clip)
                    };
                }
            }
            DisplayItem::XObject { name, .. } => {
                // Yorumlayıcı Form XObject'leri satır içinde genişletir;
                // görüntü XObject'leri `Image` olarak gelir. Bu dal yalnızca
                // çağrı kaydıdır.
                self.target
                    .draw_triangles(&[], Color::black(), &self.transform);
                let _ = name;
            }
            DisplayItem::Image {
                width,
                height,
                data,
                matrix,
            } => {
                let transform = compose_transform(&self.transform, *matrix);
                self.target.draw_image(*width, *height, data, &transform)?;
            }
            DisplayItem::Shading {
                dict,
                matrix,
                color_space,
                path,
                ..
            } => {
                // Gölgeleme: sözlükten gradyan geometrisi üretilir ve kırpma
                // ile kesilerek çizilir.
                if let Some(geometry) = crate::render::shading::shading_geometry(
                    dict,
                    path.segments(),
                    matrix,
                    color_space,
                ) {
                    self.draw_geometry(geometry, crate::content::state::WindingRule::NonZero);
                }
            }
            DisplayItem::PatternShading {
                dict,
                path,
                matrix,
                color_space,
                alpha,
                blend_mode,
                ..
            } => {
                // Gölgeleme deseni: dolgu alanı gradyanla boyanır.
                self.target.set_blend_mode(*blend_mode);
                if let Some(geometry) = crate::render::shading::shading_geometry(
                    dict,
                    path.segments(),
                    matrix,
                    color_space,
                ) {
                    let geometry = crate::render::geometry::scale_alpha(&geometry, *alpha);
                    self.draw_geometry(geometry, crate::content::state::WindingRule::NonZero);
                }
            }
            DisplayItem::PatternTiling {
                cell,
                bbox,
                x_step,
                y_step,
                matrix,
                current_ctm,
                path,
                winding,
                alpha,
                blend_mode,
                ..
            } => {
                self.draw_pattern_tiling(
                    cell,
                    *bbox,
                    *x_step,
                    *y_step,
                    *matrix,
                    *current_ctm,
                    path,
                    *winding,
                    *alpha,
                    *blend_mode,
                )?;
            }
        }
        Ok(())
    }

    /// Geometriyi hedefe gönderir.
    ///
    /// Etkin bir kırpma varsa geometri, kırpma üçgenleriyle kesişir
    /// (Sutherland–Hodgman). Kırpma yoksa geometri olduğu gibi çizilir.
    fn draw_geometry(&mut self, geometry: Geometry, winding: crate::content::state::WindingRule) {
        let _ = winding; // winding kuralı kırpma yolunun üretiminde kullanılır
        let alpha_scale = self.alpha_scale;
        let scaled_color = |color: Color| {
            Color::new(
                color.r,
                color.g,
                color.b,
                (f64::from(color.a) * alpha_scale).clamp(0.0, 1.0) as f32,
            )
        };
        match &geometry {
            Geometry::FillTriangles { vertices, color } => {
                let clipped = self.clip_vertices(vertices);
                let color = scaled_color(*color);
                self.target.draw_triangles(&clipped, color, &self.transform);
            }
            Geometry::StrokeTriangles { vertices, color } => {
                let clipped = self.clip_vertices(vertices);
                let color = scaled_color(*color);
                self.target.draw_triangles(&clipped, color, &self.transform);
            }
            Geometry::TextQuads { vertices, color } => {
                let clipped = self.clip_vertices(vertices);
                let color = scaled_color(*color);
                self.target.draw_triangles(&clipped, color, &self.transform);
            }
        }
    }

    /// Çizim çağrısı sayısı (test için).
    pub fn draw_call_count(&self) -> usize {
        self.target.draw_call_count()
    }

    /// Üçgen şiridini etkin kırpma ile keser.
    fn clip_vertices(
        &self,
        vertices: &[crate::render::geometry::Vertex],
    ) -> Vec<crate::render::geometry::Vertex> {
        if self.clip.is_empty() {
            return vertices.to_vec();
        }
        crate::render::geometry::clip_triangles(vertices, &self.clip)
    }

    /// Döşeme desenini boyar.
    ///
    /// Dolgu yolunun alanı, desen uzayındaki hücrelerin tekrarıyla doldurulur.
    /// Hücre içeriği desen uzayında yorumlanmıştır; her hücre için
    /// `desen dönüşümü × kaydırma × geçerli CTM` uygulanır.
    #[allow(clippy::too_many_arguments)]
    fn draw_pattern_tiling(
        &mut self,
        cell: &DisplayList,
        bbox: [f64; 4],
        x_step: f64,
        y_step: f64,
        matrix: crate::content::matrix::Matrix,
        current_ctm: crate::content::matrix::Matrix,
        path: &crate::content::path::Path,
        winding: crate::content::state::WindingRule,
        alpha: f64,
        blend_mode: crate::content::state::BlendMode,
    ) -> Result<(), crate::error::Error> {
        use crate::content::matrix::Matrix;

        if x_step <= 0.0 || y_step <= 0.0 {
            return Ok(());
        }
        self.target.set_blend_mode(blend_mode);

        // Dolgu alanının geometrisi (sayfa uzayında).
        let area = crate::render::geometry::fill_geometry_with_winding(
            path.segments(),
            Color::black(),
            winding,
        );
        let Geometry::FillTriangles { vertices, .. } = &area else {
            return Ok(());
        };
        if vertices.is_empty() {
            return Ok(());
        }

        // Desen dönüşümü: desen uzayı → varsayılan kullanıcı uzayı → sayfa.
        let pattern_transform = matrix.multiply(current_ctm);
        let Some(inverse) = pattern_transform.invert() else {
            return Ok(());
        };

        // Alanın sınırlayıcı kutusu desen uzayına çevrilir.
        let mut min = (f64::MAX, f64::MAX);
        let mut max = (f64::MIN, f64::MIN);
        for vertex in vertices {
            let point = inverse.transform_point(f64::from(vertex.x), f64::from(vertex.y));
            min.0 = min.0.min(point.0);
            min.1 = min.1.min(point.1);
            max.0 = max.0.max(point.0);
            max.1 = max.1.max(point.1);
        }
        // Hücre aralığı: /BBox'tan başlayarak adımlarla ilerler.
        let first_x = ((min.0 - bbox[0]) / x_step).floor() as i64;
        let first_y = ((min.1 - bbox[1]) / y_step).floor() as i64;
        let last_x = ((max.0 - bbox[0]) / x_step).ceil() as i64;
        let last_y = ((max.1 - bbox[1]) / y_step).ceil() as i64;

        // Aşırı büyük alanlarda hücre sayısı sınırlanır (bellek koruması).
        const MAX_TILES: i64 = 4096;
        let count_x = (last_x - first_x + 1).clamp(0, MAX_TILES);
        let count_y = (last_y - first_y + 1).clamp(0, MAX_TILES);

        // Dolgu alanı geçici kırpma olarak uygulanır.
        let saved_clip = std::mem::take(&mut self.clip);
        let area_triangles = crate::render::geometry::triangles_of(&area);
        self.clip = if saved_clip.is_empty() {
            area_triangles
        } else {
            intersect_clip(&saved_clip, &area_triangles)
        };

        let saved_transform = self.transform;
        let saved_alpha = self.alpha_scale;
        self.alpha_scale = alpha.clamp(0.0, 1.0);
        for row in 0..count_y {
            for column in 0..count_x {
                let offset_x = bbox[0] + (first_x + column) as f64 * x_step;
                let offset_y = bbox[1] + (first_y + row) as f64 * y_step;
                let translate = Matrix::translate(offset_x, offset_y);
                self.transform =
                    compose_transform(&saved_transform, pattern_transform.multiply(translate));
                for item in &cell.items {
                    self.render_item(item)?;
                }
            }
        }
        self.transform = saved_transform;
        self.clip = saved_clip;
        self.alpha_scale = saved_alpha;
        Ok(())
    }
}

/// İki kırpma üçgen kümesinin kesişimini hesaplar.
///
/// Sonuç, iki bölgenin kesişimidir: `a` üçgenleri `b` üçgenleriyle
/// kesilir.
fn intersect_clip(
    a: &[[crate::render::geometry::Vertex; 3]],
    b: &[[crate::render::geometry::Vertex; 3]],
) -> Vec<[crate::render::geometry::Vertex; 3]> {
    let mut out = Vec::new();
    for triangle in a {
        for clip_triangle in b {
            for piece in crate::render::geometry::clip_triangle(triangle, clip_triangle) {
                out.push(piece);
            }
        }
    }
    out
}

/// Belgeyi sayfa sayfa render etmek için yardımcı.
pub struct DocumentRenderer<'a, T: RenderTarget> {
    engine: RenderEngine<'a, T>,
}

impl<'a> DocumentRenderer<'a, TestRenderTarget> {
    /// Test amaçlı sanal render motoru oluşturur.
    pub fn for_test() -> Self {
        Self::new(RenderEngine::for_test())
    }
}

impl<'a, T: RenderTarget> DocumentRenderer<'a, T> {
    pub fn new(engine: RenderEngine<'a, T>) -> Self {
        Self { engine }
    }

    /// Render motoruna erişim.
    pub fn engine(&self) -> &RenderEngine<'a, T> {
        &self.engine
    }

    /// Render motoruna değiştirilebilir erişim.
    pub fn engine_mut(&mut self) -> &mut RenderEngine<'a, T> {
        &mut self.engine
    }

    /// Belgenin tüm sayfalarını sırayla çizer.
    ///
    /// Her sayfanın `/Contents` akışını yorumlayıp oluşan `DisplayList`'i
    /// render eder. Tekil akışlar ve akış dizileri desteklenir.
    /// Sayfaları yorumlar ve görüntüleme listelerini üretir (çizim yapmaz).
    fn interpret_all(
        &mut self,
        document: &mut Document,
        pages: &[Page],
        viewport: [f32; 2],
    ) -> Result<Vec<DisplayList>, crate::error::Error> {
        let _ = viewport;
        let mut outputs = Vec::with_capacity(pages.len());
        for page in pages {
            let resources_object = page
                .resources
                .as_ref()
                .map(|resources| document.resolve(resources))
                .transpose()?;
            let mut resources =
                Resources::from_dict(resources_object.as_ref().and_then(|value| value.as_dict()));
            // Kaynak sözlüğündeki dolaylı referanslar çözülür (font, XObject,
            // gölgeleme, desen ...).
            resources.resolve_references(&mut |value| document.resolve(value).ok());
            // Desenler (döşeme/gölgeleme) belge düzeyinde çözülür: içerik
            // akışları ve kendi kaynakları çözülmesi gerekir.
            document.resolve_patterns(&mut resources)?;
            let font_engine = document.font_engine_for_resources(&resources)?;
            // Görünür isteğe bağlı içerik grupları (OCG) ve OCMD politikaları
            // belirlenir; görünmez gruplara bağlı işaretli içerik çizilmez.
            let optional_content = document.optional_content_state()?;
            let mut interpreter =
                ContentInterpreter::new(resources.clone()).with_font_provider(&font_engine);
            if let Some(state) = optional_content {
                interpreter = interpreter.with_optional_content(Some(state));
            }
            let mut content = Vec::new();
            if let Some(contents) = page.contents.as_ref() {
                let contents = document.resolve(contents)?;
                match contents {
                    crate::object::PdfObject::Stream(stream) => content.extend(stream.data),
                    crate::object::PdfObject::Array(streams) => {
                        for stream in streams {
                            let stream = document.resolve(&stream)?;
                            match stream {
                                crate::object::PdfObject::Stream(stream) => {
                                    content.extend_from_slice(&stream.data);
                                    content.push(b'\n');
                                }
                                _ => {
                                    return Err(crate::error::Error::Other(
                                        "Contents dizisi stream içermeli".into(),
                                    ))
                                }
                            }
                        }
                    }
                    _ => {
                        return Err(crate::error::Error::Other(
                            "Contents stream veya dizi olmalı".into(),
                        ))
                    }
                }
            }
            let display = interpreter.interpret(&content)?;
            let mut display = self.expand_form_xobjects(document, display, &resources, 0)?;
            let annotations = document.annotations_for_page(page)?;
            for annotation in annotations {
                if annotation.flags.invisible || annotation.flags.hidden || annotation.flags.no_view
                {
                    continue;
                }
                let Some(ref appearance) = annotation.appearance else {
                    continue;
                };
                let Some(bbox) = appearance.bbox else {
                    continue;
                };
                let width = bbox[2] - bbox[0];
                let height = bbox[3] - bbox[1];
                if width.abs() < f64::EPSILON || height.abs() < f64::EPSILON {
                    continue;
                }
                let rect = annotation.rect();
                let placement = Matrix::new(
                    rect.width() / width,
                    0.0,
                    0.0,
                    rect.height() / height,
                    rect.x0 - bbox[0] * rect.width() / width,
                    rect.y0 - bbox[1] * rect.height() / height,
                );
                let appearance_matrix = Matrix::new(
                    appearance.matrix[0],
                    appearance.matrix[1],
                    appearance.matrix[2],
                    appearance.matrix[3],
                    appearance.matrix[4],
                    appearance.matrix[5],
                );
                let mut appearance_resources = resources.clone();
                if let Some(dict) = appearance.resources.as_ref() {
                    appearance_resources.merge_dict(dict);
                }
                let appearance_ctm = placement.multiply(appearance_matrix);
                let mut appearance_interpreter =
                    ContentInterpreter::new(appearance_resources.clone())
                        .with_font_provider(&font_engine)
                        .with_ctm(appearance_ctm);
                let appearance_display = appearance_interpreter.interpret(&appearance.data)?;
                let appearance_display = self.expand_form_xobjects(
                    document,
                    appearance_display,
                    &appearance_resources,
                    0,
                )?;
                display.items.extend(appearance_display.items);
                display
                    .non_fatal_errors
                    .extend(appearance_display.non_fatal_errors);
            }
            outputs.push(display);
        }
        Ok(outputs)
    }

    /// Tek bir sayfanın görüntüleme listesini üretir (çizim yapmaz).
    ///
    /// Tüm belgeyi yorumlamadan yalnızca istenen sayfayı işler; görüntüleyici
    /// gibi tek sayfa gösteren uygulamalar için uygundur.
    pub fn interpret_page(
        &mut self,
        document: &mut Document,
        page: &Page,
        viewport: [f32; 2],
    ) -> Result<DisplayList, crate::error::Error> {
        let mut outputs = self.interpret_all(document, std::slice::from_ref(page), viewport)?;
        outputs.pop().ok_or_else(|| {
            crate::error::Error::Other("sayfa yorumlanamadı: çıktı üretilmedi".into())
        })
    }

    /// Sayfaları yorumlar ve tek bir hedefe sırayla çizer.
    pub fn render_all(
        &mut self,
        document: &mut Document,
        pages: &[Page],
        viewport: [f32; 2],
    ) -> Result<Vec<DisplayList>, crate::error::Error> {
        let displays = self.interpret_all(document, pages, viewport)?;
        for (page, display) in pages.iter().zip(displays.iter()) {
            self.engine.render_page(page, display, viewport)?;
        }
        Ok(displays)
    }

    /// Sayfaları yorumlar ve her birini ayrı bir hedefe paralel çizer (native).
    #[cfg(feature = "parallel")]
    pub fn render_all_parallel(
        &mut self,
        document: &mut Document,
        pages: &[Page],
        viewport: [f32; 2],
    ) -> Result<
        (
            Vec<DisplayList>,
            Vec<crate::render::target::TestRenderTarget>,
        ),
        crate::error::Error,
    > {
        let displays = self.interpret_all(document, pages, viewport)?;
        use rayon::prelude::*;
        let targets: Vec<crate::render::target::TestRenderTarget> = pages
            .par_iter()
            .zip(displays.par_iter())
            .map(|(page, display)| {
                let mut engine = RenderEngine::for_test();
                engine
                    .render_page(page, display, viewport)
                    .expect("render_page");
                engine.target().clone()
            })
            .collect();
        Ok((displays, targets))
    }

    fn expand_form_xobjects(
        &self,
        document: &mut Document,
        display: DisplayList,
        resources: &Resources,
        depth: usize,
    ) -> Result<DisplayList, crate::error::Error> {
        const MAX_FORM_DEPTH: usize = 32;
        if depth > MAX_FORM_DEPTH {
            return Err(crate::error::Error::Other(
                "Form XObject iç içe geçme derinliği sınırını aştı".into(),
            ));
        }

        let mut expanded = DisplayList::new();
        expanded.non_fatal_errors = display.non_fatal_errors;
        for item in display.items {
            let DisplayItem::XObject {
                ref name,
                matrix: caller_matrix,
            } = item
            else {
                expanded.push(item);
                continue;
            };

            let Some(source) = resources.xobject(name).cloned() else {
                return Err(crate::error::Error::Other(format!(
                    "XObject kaynağı bulunamadı: /{name}"
                )));
            };
            let source = document.resolve(&source)?;
            let Some(stream) = source.as_stream() else {
                return Err(crate::error::Error::Other(format!(
                    "XObject stream olmalı: /{name}"
                )));
            };

            let subtype = stream.dict.get("Subtype").and_then(PdfObject::as_name);
            if subtype == Some("Image") {
                let mut image = decode_image_stream(&stream.dict, &stream.data)?;
                if let Some(mask_value) = stream.dict.get("SMask") {
                    let mask_object = document.resolve(mask_value)?;
                    let mask_stream = mask_object.as_stream().ok_or_else(|| {
                        crate::error::Error::Other("Image /SMask stream olmalı".into())
                    })?;
                    let mut mask_dict = mask_stream.dict.clone();
                    mask_dict
                        .entry("ColorSpace".into())
                        .or_insert_with(|| PdfObject::Name("DeviceGray".into()));
                    let mask = decode_image_stream(&mask_dict, &mask_stream.data)?;
                    if mask.0 != image.0 || mask.1 != image.1 {
                        return Err(crate::error::Error::Other(
                            "Image /SMask boyutları görüntüyle eşleşmeli".into(),
                        ));
                    }
                    let (pixels, _) = image.2.as_chunks_mut::<4>();
                    let (alphas, _) = mask.2.as_chunks::<4>();
                    for (pixel, alpha) in pixels.iter_mut().zip(alphas) {
                        pixel[3] = alpha[0];
                    }
                }
                expanded.push(DisplayItem::Image {
                    width: image.0,
                    height: image.1,
                    data: image.2,
                    matrix: caller_matrix.multiply(form_matrix(&stream.dict)?),
                });
                continue;
            }

            if subtype != Some("Form") {
                expanded.push(item);
                continue;
            }

            let form_resources = stream
                .dict
                .get("Resources")
                .map(|value| document.resolve(value))
                .transpose()?;
            let mut form_resources =
                Resources::from_dict(form_resources.as_ref().and_then(PdfObject::as_dict));
            form_resources.merge(resources);
            let form_matrix = caller_matrix.multiply(form_matrix(&stream.dict)?);
            let mut form_interpreter =
                ContentInterpreter::new(form_resources.clone()).with_ctm(form_matrix);
            let form_display = form_interpreter.interpret(&stream.data)?;
            let form_display =
                self.expand_form_xobjects(document, form_display, &form_resources, depth + 1)?;
            expanded.items.extend(form_display.items);
            expanded
                .non_fatal_errors
                .extend(form_display.non_fatal_errors);
        }

        fn decode_image_stream(
            dict: &std::collections::BTreeMap<String, PdfObject>,
            data: &[u8],
        ) -> Result<(u32, u32, Vec<u8>), crate::error::Error> {
            let width = dict
                .get("Width")
                .and_then(PdfObject::as_int)
                .ok_or_else(|| crate::error::Error::Other("Image /Width eksik".into()))?;
            let height = dict
                .get("Height")
                .and_then(PdfObject::as_int)
                .ok_or_else(|| crate::error::Error::Other("Image /Height eksik".into()))?;
            let width = u32::try_from(width)
                .map_err(|_| crate::error::Error::Other("Image /Width geçersiz".into()))?;
            let height = u32::try_from(height)
                .map_err(|_| crate::error::Error::Other("Image /Height geçersiz".into()))?;
            let bits = dict
                .get("BitsPerComponent")
                .and_then(PdfObject::as_int)
                .unwrap_or(8);
            let image_mask = dict
                .get("ImageMask")
                .and_then(|value| match value {
                    PdfObject::Boolean(value) => Some(*value),
                    _ => None,
                })
                .unwrap_or(false);
            if image_mask && bits != 1 {
                return Err(crate::error::Error::Other(
                    "ImageMask /BitsPerComponent 1 olmalı".into(),
                ));
            }
            if !matches!(bits, 1 | 2 | 4 | 8) {
                return Err(crate::error::Error::Other(
                    "Image /BitsPerComponent 1, 2, 4 veya 8 olmalı".into(),
                ));
            }
            let indexed = match dict.get("ColorSpace") {
                Some(PdfObject::Array(values)) if values.len() == 4 => {
                    if values.first().and_then(PdfObject::as_name) != Some("Indexed") {
                        return Err(crate::error::Error::Other(
                            "Image /ColorSpace dizisi Indexed olmalı".into(),
                        ));
                    }
                    let base = values[1].as_name().ok_or_else(|| {
                        crate::error::Error::Other("Indexed base renk uzayı geçersiz".into())
                    })?;
                    let channels = match base {
                        "DeviceGray" => 1,
                        "DeviceRGB" => 3,
                        other => {
                            return Err(crate::error::Error::Other(format!(
                                "Desteklenmeyen Indexed base renk uzayı: /{other}"
                            )))
                        }
                    };
                    let high = values[2].as_int().ok_or_else(|| {
                        crate::error::Error::Other("Indexed üst sınırı tamsayı olmalı".into())
                    })?;
                    let lookup = match &values[3] {
                        PdfObject::String(bytes) => bytes.clone(),
                        PdfObject::Stream(stream) => stream.data.clone(),
                        _ => {
                            return Err(crate::error::Error::Other(
                                "Indexed lookup dize veya stream olmalı".into(),
                            ))
                        }
                    };
                    if high < 0 || lookup.len() < (high as usize + 1) * channels {
                        return Err(crate::error::Error::Other(
                            "Indexed lookup tablosu yetersiz".into(),
                        ));
                    }
                    Some((channels, lookup, high as usize))
                }
                _ => None,
            };
            let channels = if image_mask || indexed.is_some() {
                1
            } else {
                match dict.get("ColorSpace").and_then(PdfObject::as_name) {
                    Some("DeviceGray") => 1usize,
                    Some("DeviceRGB") | None => 3usize,
                    Some(other) => {
                        return Err(crate::error::Error::Other(format!(
                            "Desteklenmeyen Image renk uzayı: /{other}"
                        )))
                    }
                }
            };
            let pixel_count = usize::try_from(width)
                .ok()
                .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
                .ok_or_else(|| crate::error::Error::Other("Image boyutu taşması".into()))?;
            let row_bits = usize::try_from(width)
                .ok()
                .and_then(|w| w.checked_mul(channels))
                .and_then(|samples| samples.checked_mul(bits as usize))
                .ok_or_else(|| crate::error::Error::Other("Image satır boyutu taşması".into()))?;
            let row_bytes = row_bits.div_ceil(8);
            let expected = row_bytes
                .checked_mul(usize::try_from(height).unwrap_or(0))
                .ok_or_else(|| crate::error::Error::Other("Image veri boyutu taşması".into()))?;
            if data.len() < expected {
                return Err(crate::error::Error::Other(format!(
                    "Image veri boyutu yetersiz: beklenen en az {expected}, alınan {}",
                    data.len()
                )));
            }
            let mut rgba = Vec::with_capacity(pixel_count * 4);
            let decode = dict.get("Decode").and_then(PdfObject::as_array);
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let mut samples = [0u8; 3];
                    for channel in 0..channels {
                        let sample = packed_sample(
                            &data[y * row_bytes..(y + 1) * row_bytes],
                            (x * channels + channel) * bits as usize,
                            bits as usize,
                        );
                        let max = (1u32 << bits) - 1;
                        if image_mask {
                            let decode_high = decode
                                .and_then(|values| values.get(1))
                                .and_then(PdfObject::as_real)
                                .unwrap_or(1.0);
                            let decoded = if decode_high >= 0.5 {
                                sample != 0
                            } else {
                                sample == 0
                            };
                            samples[0] = if decoded { 0 } else { 255 };
                            continue;
                        }
                        if let Some((base_channels, lookup, high)) = &indexed {
                            if sample as usize > *high {
                                return Err(crate::error::Error::Other(
                                    "Indexed image sample üst sınırı aşıyor".into(),
                                ));
                            }
                            let offset = sample as usize * *base_channels;
                            samples[..*base_channels]
                                .copy_from_slice(&lookup[offset..offset + *base_channels]);
                            break;
                        }
                        let mut value = sample as f64 / max as f64;
                        if let Some(decode) = decode {
                            let low = decode
                                .get(channel * 2)
                                .and_then(PdfObject::as_real)
                                .unwrap_or(0.0);
                            let high = decode
                                .get(channel * 2 + 1)
                                .and_then(PdfObject::as_real)
                                .unwrap_or(1.0);
                            value = low + value * (high - low);
                        }
                        samples[channel.min(2)] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                    if image_mask {
                        rgba.extend_from_slice(&[0, 0, 0, samples[0]]);
                    } else if indexed.is_some() && channels == 1 {
                        rgba.extend_from_slice(&[samples[0], samples[0], samples[0], 255]);
                    } else if indexed.is_some() {
                        rgba.extend_from_slice(&[samples[0], samples[1], samples[2], 255]);
                    } else if channels == 1 {
                        rgba.extend_from_slice(&[samples[0], samples[0], samples[0], 255]);
                    } else {
                        rgba.extend_from_slice(&[samples[0], samples[1], samples[2], 255]);
                    }
                }
            }
            Ok((width, height, rgba))
        }

        fn packed_sample(row: &[u8], bit_offset: usize, bits: usize) -> u8 {
            let mut value = 0u8;
            for index in 0..bits {
                let offset = bit_offset + index;
                let byte = row[offset / 8];
                let bit = 7 - (offset % 8);
                value = (value << 1) | ((byte >> bit) & 1);
            }
            value
        }

        fn form_matrix(
            dict: &std::collections::BTreeMap<String, PdfObject>,
        ) -> Result<Matrix, crate::error::Error> {
            let Some(value) = dict.get("Matrix") else {
                return Ok(Matrix::IDENTITY);
            };
            let Some(values) = value.as_array() else {
                return Err(crate::error::Error::Other(
                    "Form XObject /Matrix dizi olmalı".into(),
                ));
            };
            if values.len() != 6 {
                return Err(crate::error::Error::Other(
                    "Form XObject /Matrix tam olarak 6 sayı içermeli".into(),
                ));
            }
            let numbers = values
                .iter()
                .map(|value| {
                    value.as_real().ok_or_else(|| {
                        crate::error::Error::Other(
                            "Form XObject /Matrix sayılardan oluşmalı".into(),
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Matrix::new(
                numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5],
            ))
        }
        Ok(expanded)
    }
}

/// content::Color'ı geometry::Color'a dönüştürür.
fn compose_transform(base: &Mat4, matrix: Matrix) -> Mat4 {
    [
        base[0] * matrix.a as f32 + base[4] * matrix.b as f32,
        base[1] * matrix.a as f32 + base[5] * matrix.b as f32,
        0.0,
        0.0,
        base[0] * matrix.c as f32 + base[4] * matrix.d as f32,
        base[1] * matrix.c as f32 + base[5] * matrix.d as f32,
        0.0,
        0.0,
        0.0,
        0.0,
        base[10],
        0.0,
        base[0] * matrix.e as f32 + base[4] * matrix.f as f32 + base[12],
        base[1] * matrix.e as f32 + base[5] * matrix.f as f32 + base[13],
        base[14],
        1.0,
    ]
}

fn content_color_to_geometry_with_alpha(c: ContentColor, alpha: f64) -> Color {
    match c {
        ContentColor::Gray(g) => Color::new(g as f32, g as f32, g as f32, alpha as f32),
        ContentColor::Rgb(r, g, b) => Color::new(r as f32, g as f32, b as f32, alpha as f32),
        ContentColor::Cmyk(c, m, y, k) => {
            let r = (1.0 - c) * (1.0 - k);
            let g = (1.0 - m) * (1.0 - k);
            let b = (1.0 - y) * (1.0 - k);
            Color::new(r as f32, g as f32, b as f32, alpha as f32)
        }
        // Desen (pattern) renkleri doğrudan RGBA'ya çevrilemez.
        ContentColor::Pattern(_) => Color::new(0.5, 0.5, 0.5, alpha as f32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::path::Path;
    use crate::content::state::{LineCap, LineJoin, StrokeStyle, WindingRule};

    #[cfg(feature = "parallel")]
    #[test]
    fn renders_pages_in_parallel() {
        let mut buf = Vec::new();
        let mut offsets = [0usize; 5];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n",
        );
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n",
        );
        offsets[4] = buf.len();
        buf.extend_from_slice(
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n",
        );
        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets[1..] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut document = Document::load(buf).unwrap();
        let pages = document.pages().unwrap();
        let mut renderer = DocumentRenderer::for_test();
        let (displays, targets) = renderer
            .render_all_parallel(&mut document, &pages, [100.0, 100.0])
            .unwrap();
        assert_eq!(displays.len(), 2);
        assert_eq!(targets.len(), 2);
    }

    #[test]
    fn interpret_page_handles_single_page() {
        let mut buf = Vec::new();
        let mut offsets = [0usize; 5];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
              /Contents 4 0 R /Resources << >> >>\nendobj\n",
        );
        offsets[4] = buf.len();
        let content = b"0 0 50 50 re f";
        buf.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        buf.extend_from_slice(content);
        buf.extend_from_slice(b"\nendstream\nendobj\n");
        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets[1..] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut document = Document::load(buf).unwrap();
        let pages = document.pages().unwrap();
        let mut renderer = DocumentRenderer::for_test();
        let display = renderer
            .interpret_page(&mut document, &pages[0], [100.0, 100.0])
            .unwrap();
        assert!(!display.items.is_empty());
    }

    #[test]
    fn renders_fill_path() {
        let mut engine = RenderEngine::for_test();
        let mut path = Path::new();
        path.rect(0.0, 0.0, 100.0, 100.0);
        let display = DisplayList {
            items: vec![DisplayItem::FillPath {
                path,
                color: ContentColor::Rgb(1.0, 0.0, 0.0),
                winding: WindingRule::NonZero,
                alpha: 1.0,
                blend_mode: crate::content::state::BlendMode::Normal,
            }],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();
        assert!(engine.draw_call_count() >= 1);
    }

    /// Görüntü yükleme hatası (ör. WebGL doku hatası) motor tarafından
    /// panik yerine hata olarak yayılmalıdır.
    #[test]
    fn image_draw_failure_is_propagated() {
        /// Her `draw_image` çağrısında hata döndüren hedef.
        struct FailingTarget;

        impl crate::render::target::RenderTarget for FailingTarget {
            fn viewport(&mut self, _width: f32, _height: f32) {}
            fn clear(&mut self, _color: Color) {}
            fn draw_triangles(
                &mut self,
                _vertices: &[crate::render::geometry::Vertex],
                _color: Color,
                _transform: &crate::render::transform::Mat4,
            ) {
            }
            fn draw_image(
                &mut self,
                _width: u32,
                _height: u32,
                _data: &[u8],
                _transform: &crate::render::transform::Mat4,
            ) -> Result<(), crate::error::Error> {
                Err(crate::error::Error::Other("doku yüklenemedi".into()))
            }
            fn set_blend_mode(&mut self, _mode: crate::content::state::BlendMode) {}
            fn set_transform(&mut self, _matrix: &crate::render::transform::Mat4) {}
            fn draw_call_count(&self) -> usize {
                0
            }
        }

        let mut engine = RenderEngine::new(FailingTarget);
        let display = DisplayList {
            items: vec![DisplayItem::Image {
                width: 1,
                height: 1,
                data: vec![0, 0, 0, 255],
                matrix: crate::content::matrix::Matrix::IDENTITY,
            }],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        let error = engine
            .render_page(&page, &display, [800.0, 600.0])
            .expect_err("doku hatası yayılmalı");
        assert!(error.to_string().contains("doku"));
    }

    #[test]
    fn renders_stroke_path() {
        let mut engine = RenderEngine::for_test();
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(100.0, 0.0);
        let style = StrokeStyle {
            line_width: 2.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            dash_pattern: Vec::new(),
            dash_phase: 0.0,
        };
        let display = DisplayList {
            items: vec![DisplayItem::StrokePath {
                path,
                color: ContentColor::Rgb(0.0, 0.0, 1.0),
                style,
                alpha: 1.0,
                blend_mode: crate::content::state::BlendMode::Normal,
            }],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();
        assert!(engine.draw_call_count() >= 1);
    }

    #[test]
    fn renders_text() {
        let mut engine = RenderEngine::for_test();
        let run = crate::content::text::TextRun {
            font_name: "F1".into(),
            font_size: 12.0,
            rendering_mode: crate::content::text::TextRenderingMode::Fill,
            chars: vec![crate::content::text::TextChar {
                code: 0x41,
                x: 10.0,
                y: 20.0,
                advance: 6.0,
                width: 500.0,
                outline: None,
                ..Default::default()
            }],
        };
        let display = DisplayList {
            items: vec![DisplayItem::Text { run }],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();
        assert!(engine.draw_call_count() >= 1);
    }

    #[test]
    fn text_rendering_modes_split_fill_stroke_and_clip() {
        let mut engine = RenderEngine::for_test();
        let outline = vec![vec![
            crate::content::PathSegment::MoveTo { x: 0.0, y: 0.0 },
            crate::content::PathSegment::LineTo { x: 1.0, y: 0.0 },
            crate::content::PathSegment::LineTo { x: 1.0, y: 1.0 },
            crate::content::PathSegment::LineTo { x: 0.0, y: 1.0 },
            crate::content::PathSegment::Close,
        ]];
        let run = crate::content::text::TextRun {
            font_name: "F1".into(),
            font_size: 12.0,
            rendering_mode: crate::content::text::TextRenderingMode::FillStrokeClip,
            chars: vec![crate::content::text::TextChar {
                code: 0x41,
                x: 10.0,
                y: 20.0,
                advance: 6.0,
                width: 500.0,
                outline: Some(outline),
                ..Default::default()
            }],
        };
        let display = DisplayList {
            items: vec![DisplayItem::Text { run }],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();
        assert_eq!(engine.draw_call_count(), 2);
        // Metin kırpma modu etkin kırpma bölgesi belirlemeli (kare kontur →
        // iki üçgen).
        assert_eq!(engine.clip_triangles().len(), 2);
        assert!(engine.has_clip());
    }

    #[test]
    fn viewport_and_clear_applied() {
        let mut engine = RenderEngine::for_test();
        let display = DisplayList::new();
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine
            .render_page(&page, &display, [1024.0, 768.0])
            .unwrap();
        let target = engine.target();
        assert_eq!(target.viewport_size, Some((1024.0, 768.0)));
        assert_eq!(target.clear_color, Some(Color::new(1.0, 1.0, 1.0, 1.0)));
    }

    #[test]
    fn clip_path_sets_effective_clip() {
        let mut engine = RenderEngine::for_test();
        let mut path = Path::new();
        path.rect(0.0, 0.0, 100.0, 100.0);
        let display = DisplayList {
            items: vec![DisplayItem::ClipPath {
                path,
                winding: WindingRule::NonZero,
            }],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();
        // Dikdörtgen kırpma yolu iki üçgen olarak üretilir.
        assert_eq!(engine.clip_triangles().len(), 2);
        assert!(engine.has_clip());
    }

    /// Kırpma uygulanmalı: kırpma bölgesinin dışındaki çizim kırpılmalı.
    #[test]
    fn clip_removes_geometry_outside_region() {
        let mut engine = RenderEngine::for_test();
        // Kırpma bölgesi: (0,0)-(50,50) kare.
        let mut clip_path = Path::new();
        clip_path.rect(0.0, 0.0, 50.0, 50.0);
        // Çizim: (0,0)-(100,100) kare (kırpma alanının dışına taşıyor).
        let mut draw_path = Path::new();
        draw_path.rect(0.0, 0.0, 100.0, 100.0);

        let display = DisplayList {
            items: vec![
                DisplayItem::ClipPath {
                    path: clip_path,
                    winding: WindingRule::NonZero,
                },
                DisplayItem::FillPath {
                    path: draw_path,
                    color: ContentColor::Rgb(1.0, 0.0, 0.0),
                    winding: WindingRule::NonZero,
                    alpha: 1.0,
                    blend_mode: crate::content::state::BlendMode::Normal,
                },
            ],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();

        // Kırpılmış geometri: orijinal 100x100 kareden yalnızca 50x50'lik
        // kısmı kalmalı (alan = 2500).
        let target = engine.target();
        let call = target.last_call().expect("çizim çağrısı var");
        let vertices = match &call.geometry {
            Geometry::FillTriangles { vertices, .. } => vertices,
            Geometry::StrokeTriangles { vertices, .. } => vertices,
            Geometry::TextQuads { vertices, .. } => vertices,
        };
        let area: f64 = vertices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|triangle| {
                let area = (triangle[1].x - triangle[0].x) * (triangle[2].y - triangle[0].y)
                    - (triangle[2].x - triangle[0].x) * (triangle[1].y - triangle[0].y);
                f64::from(area.abs() / 2.0)
            })
            .sum();
        assert!(
            (area - 2500.0).abs() < 1.0,
            "kırpılmış alan 2500 olmalıydı, {area} bulundu"
        );
    }

    /// `Q` operatörü kırpma yolunu geri yüklemeli.
    #[test]
    fn restore_clip_clears_region() {
        let mut engine = RenderEngine::for_test();
        let mut clip_path = Path::new();
        clip_path.rect(0.0, 0.0, 50.0, 50.0);
        let display = DisplayList {
            items: vec![
                DisplayItem::ClipPath {
                    path: clip_path,
                    winding: WindingRule::NonZero,
                },
                DisplayItem::RestoreClip { clip: None },
            ],
            non_fatal_errors: Vec::new(),
        };
        let page = Page {
            object_number: 1,
            generation: 0,
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: 0,
            user_unit: 1.0,
            resources: None,
            contents: None,
            annots: None,
        };
        engine.render_page(&page, &display, [800.0, 600.0]).unwrap();
        assert!(!engine.has_clip(), "kırpma geri yüklenmeliydi");
    }
}
