//! İçerik akışı yorumlayıcı.
//!
//! Bu modül bir PDF içerik akışını (content stream) cihaz bağımsız
//! **görüntüleme listesi** (display list) içine çevirir. Yorumlayıcı ISO
//! 32000-1 Bölüm 8.9 kapsamındaki operatörlerin büyük bölümünü tanır.
//!
//! Üretilen [`DisplayItem`] öğeleri `render` katmanında font geometrisi, renk
//! uzayı ve kırpma bilgisiyle birlikte çıktı hedefine (vektör veya yazılımsal
//! raster) çizilir. Form XObject'ler yorumlama sırasında satır içinde
//! genişletilir, görüntüler `DisplayItem::Image` olarak üretilir.
//!
//! Hata modeli: **yapısal** hatalar (kayıp xref, bozuk operatör) `Err`
//! döner; yorumlanamayan operatörler ise hata üretmez, görmezden gelinir ve
//! `non_fatal_errors` ile raporlanır.

use crate::content::color::{Color, ColorSpace};
use crate::content::matrix::Matrix;
use crate::content::path::Path;
use crate::content::resources::Resources;
use crate::content::state::{
    BlendMode, GraphicsStateStack, LineCap, LineJoin, RenderingIntent, WindingRule,
};
use crate::content::text::{
    default_width_1000, is_space_code, FontProvider, TextChar, TextRenderingMode, TextRun,
};
use crate::content::{ContentStream, Operation};
use crate::error::Result;
use crate::object::PdfObject;

/// Görüntüleme listesindeki tek bir çizim öğesi.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayItem {
    /// Dolguya yönelik kapatılmış veya açık yol (`f`, `f*`, `B`...).
    FillPath {
        /// Yol geometrisi.
        path: Path,
        /// Dolgu rengi.
        color: Color,
        /// Alan kuralı (sıfır-olmayan veya tek/çift).
        winding: WindingRule,
        /// Non-stroking alpha constant from the active graphics state.
        alpha: f64,
        /// Compositing blend mode from the active graphics state.
        blend_mode: BlendMode,
    },

    /// Anahat çizimi (`S`, `s`, `B`...).
    StrokePath {
        /// Yol geometrisi.
        path: Path,
        /// Anahat rengi.
        color: Color,
        /// Kalınlık, uç, birleşim, desen.
        style: crate::content::state::StrokeStyle,
        /// Stroking alpha constant from the active graphics state.
        alpha: f64,
        /// Compositing blend mode from the active graphics state.
        blend_mode: BlendMode,
    },

    /// Kırpma yolu (`W`, `W*`).
    ClipPath {
        /// Yol geometrisi.
        path: Path,
        /// Alan kuralı.
        winding: WindingRule,
    },

    /// Kırpma durumunun geri yüklenmesi (`Q` operatörü).
    ///
    /// Kırpma yolu grafik durumunun parçası olduğu için `Q` operatörü,
    /// geri yüklenen kırpma yolunu bildirir. `clip` `None` ise kırpma
    /// kaldırılır.
    RestoreClip {
        /// Geri yüklenen kırpma yolu (yoksa kırpma kaldırılır).
        clip: Option<crate::content::state::ClipPath>,
    },

    /// Metin bloğu (`BT`/`ET` içinde üretilen run).
    Text {
        /// Üretilen metin bloğu.
        run: TextRun,
    },

    /// Harici nesne çağrısı (`Do`).
    XObject {
        /// Çağrılan XObject kaynak adı.
        name: String,
        /// Current graphics CTM at the invocation site.
        matrix: Matrix,
    },

    /// Raster image XObject.
    Image {
        /// Pixel width.
        width: u32,
        /// Pixel height.
        height: u32,
        /// RGBA8 pixel data.
        data: Vec<u8>,
        /// Image-space to user-space PDF transform.
        matrix: Matrix,
    },

    /// Gölgeleme deseniyle dolgu (PatternType 2) — ISO 32000-1, 8.7.4.3.2.
    ///
    /// Dolgu alanı, desenin gölgeleme sözlüğündeki gradyanla boyanır.
    PatternShading {
        /// Desen kaynak adı.
        name: String,
        /// Gölgeleme sözlüğü.
        dict: std::collections::BTreeMap<String, PdfObject>,
        /// Dolgu yolu (CTM uygulanmış).
        path: Path,
        /// Boyama anındaki CTM.
        matrix: Matrix,
        /// Boyama renk uzayı.
        color_space: crate::content::color::ColorSpace,
        /// Non-stroking alpha constant.
        alpha: f64,
        /// Compositing blend mode.
        blend_mode: BlendMode,
    },

    /// Döşeme deseniyle dolgu (PatternType 1) — ISO 32000-1, 8.7.4.3.1.
    ///
    /// Hücre içeriği `cell` içinde, desen uzayında yorumlanmış olarak taşınır;
    /// döşeme (tekrar) motor tarafından uygulanır.
    PatternTiling {
        /// Desen kaynak adı.
        name: String,
        /// Hücre içeriğinin görüntüleme listesi (desen uzayında).
        cell: DisplayList,
        /// Hücre sınırları (`/BBox`).
        bbox: [f64; 4],
        /// Döşeme adımı (`/XStep`).
        x_step: f64,
        /// Döşeme adımı (`/YStep`).
        y_step: f64,
        /// Desen dönüşümü (`/Matrix`).
        matrix: Matrix,
        /// Boyama anındaki CTM.
        current_ctm: Matrix,
        /// Dolgu yolu (CTM uygulanmış).
        path: Path,
        /// Alan kuralı.
        winding: WindingRule,
        /// Non-stroking alpha constant.
        alpha: f64,
        /// Compositing blend mode.
        blend_mode: BlendMode,
    },

    /// Shading doldurma (`sh` operatörü) — ISO 32000-1 Bölüm 8.9.8.    ///
    /// Gölgeleme sözlüğü `/Shading` kaynağından alınır; render katmanı
    /// gradyanı üretir. `sh` operatörü mevcut dolgu renk uzayında boyar.
    Shading {
        /// Gölgeleme kaynak adı (`/Sh1` gibi).
        name: String,
        /// Gölgeleme sözlüğü (`/Shading` kaynağından).
        dict: std::collections::BTreeMap<String, PdfObject>,
        /// Current graphics CTM at the invocation site.
        matrix: Matrix,
        /// Boyama için kullanılan renk uzayı (mevcut dolgu renk uzayı).
        color_space: crate::content::color::ColorSpace,
        /// `sh` çağrısındaki yol (boyama alanı; CTM uygulanmış).
        path: Path,
    },
}

impl DisplayItem {
    /// Öğe bir metin bloğu mu?
    pub fn is_text(&self) -> bool {
        matches!(self, DisplayItem::Text { .. })
    }

    /// Öğe bir yol mu?
    pub fn is_path(&self) -> bool {
        matches!(
            self,
            DisplayItem::FillPath { .. }
                | DisplayItem::StrokePath { .. }
                | DisplayItem::ClipPath { .. }
        )
    }
}

/// Cihaz bağımsız çizim çıktısı.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayList {
    /// Sıralı çizim öğeleri.
    pub items: Vec<DisplayItem>,

    /// Yorum sırasında karşılaşılan kurtarılabilir sorunlar.
    pub non_fatal_errors: Vec<String>,
}

impl DisplayList {
    /// Boş liste.
    pub fn new() -> Self {
        Self::default()
    }

    /// Öğe ekler.
    pub fn push(&mut self, item: DisplayItem) {
        self.items.push(item);
    }

    /// Öğe sayısı.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Boş mu?
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Metin öğelerini döndürür.
    pub fn texts(&self) -> impl Iterator<Item = &TextRun> {
        self.items.iter().filter_map(|item| match item {
            DisplayItem::Text { run } => Some(run),
            _ => None,
        })
    }

    /// Yol içeren öğeleri sayar.
    pub fn path_count(&self) -> usize {
        self.items.iter().filter(|item| item.is_path()).count()
    }
}

/// `BT`/`ET` içinde yürütülen metin nesnesi.
#[derive(Debug, Clone, PartialEq)]
struct TextObject {
    font_name: String,
    font_size: f64,
    rendering_mode: TextRenderingMode,
    line_matrix: Matrix,
    text_matrix: Matrix,
    chars: Vec<TextChar>,
}

impl TextObject {
    fn new() -> Self {
        Self {
            font_name: String::new(),
            font_size: 0.0,
            rendering_mode: TextRenderingMode::Fill,
            line_matrix: Matrix::IDENTITY,
            text_matrix: Matrix::IDENTITY,
            chars: Vec::new(),
        }
    }

    fn set_font(&mut self, name: String, size: f64) {
        self.font_name = name;
        self.font_size = size;
    }

    fn set_line_matrix(&mut self, matrix: Matrix) {
        self.line_matrix = matrix;
        self.text_matrix = matrix;
    }

    fn translate_line(&mut self, tx: f64, ty: f64) {
        self.line_matrix = Matrix::translate(tx, ty).multiply(self.line_matrix);
        self.text_matrix = self.line_matrix;
    }

    fn adjust(&mut self, tx: f64) {
        self.text_matrix = Matrix::translate(tx, 0.0).multiply(self.text_matrix);
    }

    fn show_char(
        &mut self,
        code: u32,
        width_1000: f64,
        advance: f64,
        outline: Option<Vec<Vec<crate::content::path::PathSegment>>>,
        color: crate::content::color::Color,
        stroke_color: crate::content::color::Color,
    ) {
        let (x, y) = self.text_matrix.transform_point(0.0, 0.0);
        let user_advance = self.text_matrix.a * advance;
        self.chars.push(TextChar {
            code,
            x,
            y,
            advance: user_advance,
            width: width_1000,
            outline,
            color,
            stroke_color,
        });
        self.text_matrix = Matrix::translate(advance, 0.0).multiply(self.text_matrix);
    }

    fn finish(&self) -> TextRun {
        TextRun {
            font_name: self.font_name.clone(),
            font_size: self.font_size,
            rendering_mode: self.rendering_mode,
            chars: self.chars.clone(),
        }
    }
}

/// İçerik akışı yorumlayıcı.
pub struct ContentInterpreter<'a> {
    resources: Resources,
    font_provider: Option<&'a dyn FontProvider>,
    stack: GraphicsStateStack,
    path: Path,
    display: DisplayList,
    text: Option<TextObject>,
    /// `BI` ile gelen satır içi görüntü sözlüğü; `ID` işlendiğinde kullanılır.
    inline_image_dict: Option<std::collections::BTreeMap<String, PdfObject>>,
    /// Görünür olmayan isteğe bağlı içerik bölümlerinin derinliği.
    ///
    /// `BDC`/`BMC` ile başlatılan ve görünmez bir OCG'ye bağlı bölümler
    /// sırasında çizim çıktısı üretilmez (ISO 32000-1, 8.11.4).
    hidden_depth: usize,
    /// İşaretli içerik bölümlerinin yığını (görünürlük durumu).
    marked_sections: Vec<bool>,
    /// Görünür isteğe bağlı içerik gruplarının nesne numaraları.
    ///
    /// `None` ise tüm gruplar görünür kabul edilir.
    visible_ocgs: Option<std::collections::HashSet<u32>>,
    /// İsteğe bağlı içerik durumu (OCG görünürlüğü + OCMD politikaları).
    optional_content: Option<crate::content::optional::OptionalContent>,
}

impl<'a> ContentInterpreter<'a> {
    /// Verilen kaynaklarla yorumlayıcı oluşturur.
    pub fn new(resources: Resources) -> Self {
        Self {
            resources,
            font_provider: None,
            stack: GraphicsStateStack::new(),
            path: Path::new(),
            display: DisplayList::new(),
            text: None,
            inline_image_dict: None,
            hidden_depth: 0,
            marked_sections: Vec::new(),
            visible_ocgs: None,
            optional_content: None,
        }
    }

    /// Görünür isteğe bağlı içerik gruplarını (OCG) belirtir.
    ///
    /// `None` (varsayılan) tüm grupların görünür olduğu anlamına gelir.
    pub fn with_visible_ocgs(mut self, visible: Option<std::collections::HashSet<u32>>) -> Self {
        self.visible_ocgs = visible;
        self
    }

    /// İsteğe bağlı içerik durumunu (OCG + OCMD) belirtir.
    pub fn with_optional_content(
        mut self,
        state: Option<crate::content::optional::OptionalContent>,
    ) -> Self {
        self.optional_content = state.clone();
        self.visible_ocgs = state.map(|state| state.visible);
        self
    }

    /// Yorumlayıcının başlangıç CTM'sini ayarlar.
    pub fn with_ctm(mut self, ctm: Matrix) -> Self {
        self.stack.current_mut().ctm = ctm;
        self
    }

    /// Varsayılan (kaynakları olmayan) yorumlayıcı oluşturur.
    pub fn without_resources() -> Self {
        Self::new(Resources::default())
    }

    /// Font ölçüm sağlayıcıyı bağlar.
    pub fn with_font_provider(mut self, provider: &'a dyn FontProvider) -> Self {
        self.font_provider = Some(provider);
        self
    }

    /// İçerik akışını yorumlar ve görüntüleme listesini döndürür.
    pub fn interpret(&mut self, stream: &[u8]) -> Result<DisplayList> {
        let mut content = ContentStream::new(stream);
        for operation in content.operations()? {
            self.execute(&operation);
        }
        self.finish_text();
        Ok(self.display.clone())
    }

    /// Aktif kaynak setini döndürür.
    pub fn resources(&self) -> &Resources {
        &self.resources
    }

    /// Aktif grafik durum yığınını dördürür.
    pub fn state_stack(&self) -> &GraphicsStateStack {
        &self.stack
    }

    /// Tek bir operatörü yürütür.
    fn execute(&mut self, operation: &Operation) {
        match operation.operator.as_str() {
            // --- Grafik durumu yığını ---
            "q" => self.stack.push(),
            "Q" => {
                let popped = self.stack.pop();
                // Kırpma yolu grafik durumunun parçasıdır: geri yüklenen
                // kırpma yolu, gerçekten değiştiyse görüntüleme listesine
                // bildirilir.
                let restored = self.stack.current().clip.clone();
                let previous = popped.as_ref().and_then(|state| state.clip.clone());
                if previous != restored {
                    self.display
                        .push(DisplayItem::RestoreClip { clip: restored });
                }
            }

            // --- Dönüşüm ---
            "cm" => {
                if let (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                    operand_number(&operation.operands, 4),
                    operand_number(&operation.operands, 5),
                ) {
                    self.stack
                        .current_mut()
                        .concat_ctm(Matrix::new(a, b, c, d, e, f));
                }
            }

            // --- Durum parametreleri ---
            "w" => {
                if let Some(width) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().stroke_style.line_width = width.max(0.0);
                }
            }
            "J" => {
                if let Some(value) = operation.operands.first().and_then(PdfObject::as_int) {
                    self.stack.current_mut().stroke_style.line_cap = LineCap::from_int(value);
                }
            }
            "j" => {
                if let Some(value) = operation.operands.first().and_then(PdfObject::as_int) {
                    self.stack.current_mut().stroke_style.line_join = LineJoin::from_int(value);
                }
            }
            "M" => {
                if let Some(limit) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().stroke_style.miter_limit = limit.max(1.0);
                }
            }
            "d" => {
                if let Some(PdfObject::Array(pattern)) = operation.operands.first() {
                    let pattern: Vec<f64> = pattern.iter().filter_map(|v| v.as_real()).collect();
                    let phase = operand_number(&operation.operands, 1).unwrap_or(0.0);
                    let style = &mut self.stack.current_mut().stroke_style;
                    style.dash_pattern = pattern;
                    style.dash_phase = phase;
                }
            }
            "ri" => {
                if let Some(PdfObject::Name(name)) = operation.operands.first() {
                    self.stack.current_mut().rendering_intent = RenderingIntent::from_name(name);
                }
            }
            "i" => {
                if let Some(value) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().flatness = value.clamp(0.0, 100.0);
                }
            }
            "gs" => self.apply_ext_g_state(operation),

            // --- Yol oluşturma ---
            "m" => {
                if let (Some(x), Some(y)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                ) {
                    self.path.move_to(x, y);
                }
            }
            "l" => {
                if let (Some(x), Some(y)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                ) {
                    self.path.line_to(x, y);
                }
            }
            "c" => {
                if let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                    operand_number(&operation.operands, 4),
                    operand_number(&operation.operands, 5),
                ) {
                    self.path.cubic_to(x1, y1, x2, y2, x3, y3);
                }
            }
            "v" => {
                if let (Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                ) {
                    let (x1, y1) = self.path.current_point();
                    self.path.cubic_to(x1, y1, x2, y2, x3, y3);
                }
            }
            "y" => {
                if let (Some(x1), Some(y1), Some(x3), Some(y3)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                ) {
                    self.path.cubic_to(x1, y1, x3, y3, x3, y3);
                }
            }
            "h" => self.path.close(),
            "re" => {
                if let (Some(x), Some(y), Some(w), Some(h)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                ) {
                    self.path.rect(x, y, w, h);
                }
            }

            // --- Yol boyama ---
            "S" => self.stroke_path(),
            "s" => {
                self.path.close();
                self.stroke_path();
            }
            "f" | "F" => self.fill_path(WindingRule::NonZero),
            "f*" => self.fill_path(WindingRule::EvenOdd),
            "B" => {
                self.fill_and_stroke_path(WindingRule::NonZero);
            }
            "B*" => {
                self.fill_and_stroke_path(WindingRule::EvenOdd);
            }
            "b" => {
                self.path.close();
                self.fill_and_stroke_path(WindingRule::NonZero);
            }
            "b*" => {
                self.path.close();
                self.fill_and_stroke_path(WindingRule::EvenOdd);
            }
            "n" => self.path.clear(),

            // --- Kırpma ---
            "W" => self.clip(WindingRule::NonZero),
            "W*" => self.clip(WindingRule::EvenOdd),

            // --- Renk ---
            "CS" => {
                if let Some(PdfObject::Name(name)) = operation.operands.first() {
                    let space = self.resolve_color_space(name);
                    self.stack.current_mut().set_color_space(true, space);
                }
            }
            "cs" => {
                if let Some(PdfObject::Name(name)) = operation.operands.first() {
                    let space = self.resolve_color_space(name);
                    self.stack.current_mut().set_color_space(false, space);
                }
            }
            "SC" | "SCN" => {
                self.set_color_from_operands(operation, true);
            }
            "sc" | "scn" => {
                self.set_color_from_operands(operation, false);
            }
            "G" => {
                if let Some(g) = operand_number(&operation.operands, 0) {
                    let state = self.stack.current_mut();
                    state.stroke_color_space = ColorSpace::DeviceGray;
                    state.stroke_color = Color::Gray(g);
                }
            }
            "g" => {
                if let Some(g) = operand_number(&operation.operands, 0) {
                    let state = self.stack.current_mut();
                    state.fill_color_space = ColorSpace::DeviceGray;
                    state.fill_color = Color::Gray(g);
                }
            }
            "RG" => {
                if let (Some(r), Some(g), Some(b)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                ) {
                    let state = self.stack.current_mut();
                    state.stroke_color_space = ColorSpace::DeviceRgb;
                    state.stroke_color = Color::Rgb(r, g, b);
                }
            }
            "rg" => {
                if let (Some(r), Some(g), Some(b)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                ) {
                    let state = self.stack.current_mut();
                    state.fill_color_space = ColorSpace::DeviceRgb;
                    state.fill_color = Color::Rgb(r, g, b);
                }
            }
            "K" => {
                if let (Some(c), Some(m), Some(y), Some(k)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                ) {
                    let state = self.stack.current_mut();
                    state.stroke_color_space = ColorSpace::DeviceCmyk;
                    state.stroke_color = Color::Cmyk(c, m, y, k);
                }
            }
            "k" => {
                if let (Some(c), Some(m), Some(y), Some(k)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                ) {
                    let state = self.stack.current_mut();
                    state.fill_color_space = ColorSpace::DeviceCmyk;
                    state.fill_color = Color::Cmyk(c, m, y, k);
                }
            }

            // --- Metin ---
            "BT" => {
                self.text = Some(TextObject::new());
            }
            "ET" => self.finish_text(),
            "Tf" => {
                if let (Some(PdfObject::Name(name)), Some(size)) = (
                    operation.operands.first(),
                    operand_number(&operation.operands, 1),
                ) {
                    self.stack.current_mut().text_state.font_name = Some(name.clone());
                    self.stack.current_mut().text_state.font_size = size;
                    if let Some(text) = self.text.as_mut() {
                        text.set_font(name.clone(), size);
                    }
                }
            }
            "Tc" => {
                if let Some(value) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().text_state.char_spacing = value;
                }
            }
            "Tw" => {
                if let Some(value) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().text_state.word_spacing = value;
                }
            }
            "Tz" => {
                if let Some(value) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().text_state.horizontal_scale = value;
                }
            }
            "TL" => {
                if let Some(value) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().text_state.leading = value;
                }
            }
            "Tr" => {
                if let Some(value) = operation.operands.first().and_then(PdfObject::as_int) {
                    let mode = TextRenderingMode::from_int(value);
                    self.stack.current_mut().text_state.rendering_mode = mode;
                    if let Some(text) = self.text.as_mut() {
                        text.rendering_mode = mode;
                    }
                }
            }
            "Ts" => {
                if let Some(value) = operand_number(&operation.operands, 0) {
                    self.stack.current_mut().text_state.rise = value;
                }
            }
            "Td" => {
                if let (Some(tx), Some(ty)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                ) {
                    if let Some(text) = self.text.as_mut() {
                        text.translate_line(tx, ty);
                    }
                }
            }
            "TD" => {
                if let (Some(tx), Some(ty)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                ) {
                    self.stack.current_mut().text_state.leading = -ty;
                    if let Some(text) = self.text.as_mut() {
                        text.translate_line(tx, ty);
                    }
                }
            }
            "Tm" => {
                if let (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operand_number(&operation.operands, 2),
                    operand_number(&operation.operands, 3),
                    operand_number(&operation.operands, 4),
                    operand_number(&operation.operands, 5),
                ) {
                    if let Some(text) = self.text.as_mut() {
                        text.set_line_matrix(Matrix::new(a, b, c, d, e, f));
                    }
                }
            }
            "T*" => {
                let leading = self.stack.current().text_state.leading;
                if let Some(text) = self.text.as_mut() {
                    text.translate_line(0.0, -leading);
                }
            }
            "Tj" => {
                if let Some(PdfObject::String(bytes)) = operation.operands.first() {
                    self.show_string(bytes);
                }
            }
            "TJ" => {
                if let Some(PdfObject::Array(items)) = operation.operands.first() {
                    self.show_array(items);
                }
            }
            "'" => {
                let leading = self.stack.current().text_state.leading;
                if let Some(text) = self.text.as_mut() {
                    text.translate_line(0.0, -leading);
                }
                if let Some(PdfObject::String(bytes)) = operation.operands.first() {
                    self.show_string(bytes);
                }
            }
            "\"" => {
                if let (Some(aw), Some(ac), Some(PdfObject::String(bytes))) = (
                    operand_number(&operation.operands, 0),
                    operand_number(&operation.operands, 1),
                    operation.operands.get(2),
                ) {
                    self.stack.current_mut().text_state.word_spacing = aw;
                    self.stack.current_mut().text_state.char_spacing = ac;
                    let leading = self.stack.current().text_state.leading;
                    if let Some(text) = self.text.as_mut() {
                        text.translate_line(0.0, -leading);
                    }
                    self.show_string(bytes);
                }
            }

            // --- Satır içi (inline) görüntü ---
            "BI" => {
                // Görüntü sözlüğü `BI` operandıdır; `ID` operandı ham veriyi taşır.
                self.inline_image_dict = operation
                    .operands
                    .first()
                    .and_then(PdfObject::as_dict)
                    .cloned();
            }
            "ID" => {
                let Some(dict) = self.inline_image_dict.take() else {
                    return;
                };
                let data = match operation.operands.first() {
                    Some(PdfObject::String(bytes)) => bytes.clone(),
                    _ => Vec::new(),
                };
                self.push_display(DisplayItem::Image {
                    // Satır içi görüntü sözlüğünde kısaltmalar kullanılır:
                    // `/W` genişlik, `/H` yükseklik (ISO 32000-1 Tablo 92).
                    width: dict.get("W").and_then(PdfObject::as_int).unwrap_or(0) as u32,
                    height: dict.get("H").and_then(PdfObject::as_int).unwrap_or(0) as u32,
                    data,
                    matrix: self.stack.current().ctm,
                });
            }

            // --- Gölgeleme (sh) ---
            "sh" => {
                // `sh` operandı: /Shading kaynak adı. Gölgeleme sözlüğü
                // sayfa kaynaklarındaki `/Shading` alt sözlüğünde aranır.
                if let Some(PdfObject::Name(name)) = operation.operands.first() {
                    let dict = self
                        .resources
                        .shadings
                        .get(name)
                        .and_then(PdfObject::as_dict)
                        .cloned();
                    if let Some(dict) = dict {
                        self.push_display(DisplayItem::Shading {
                            name: name.clone(),
                            dict,
                            matrix: self.stack.current().ctm,
                            color_space: self.stack.current().fill_color_space.clone(),
                            path: self.path.transformed(self.stack.current().ctm),
                        });
                    } else {
                        self.display
                            .non_fatal_errors
                            .push(format!("bulunamayan Shading: /{}", name));
                    }
                }
            }

            // --- Harici nesneler ---
            "BMC" | "BDC" => {
                // İşaretli içerik bölümü (ISO 32000-1, 14.8). Bölüm, görünmez
                // bir isteğe bağlı içerik grubuna bağlıysa içeriği gizlenir.
                let hidden = self.marked_section_is_hidden(operation);
                self.marked_sections.push(hidden);
                if hidden {
                    self.hidden_depth += 1;
                }
            }
            "EMC" => {
                if let Some(hidden) = self.marked_sections.pop() {
                    if hidden {
                        self.hidden_depth = self.hidden_depth.saturating_sub(1);
                    }
                }
            }
            "MP" | "DP" => {
                // İşaretli nokta: çizim üretmez, yalnızca yapısal bilgidir.
            }

            "Do" => {
                if let Some(PdfObject::Name(name)) = operation.operands.first() {
                    self.push_display(DisplayItem::XObject {
                        name: name.clone(),
                        matrix: self.stack.current().ctm,
                    });
                }
            }

            _ => {
                // Bilinmeyen operatörleri sessizce atlarız; günlüğe yazarız.
                self.display
                    .non_fatal_errors
                    .push(format!("tanınmayan operatör: {}", operation.operator));
            }
        }
    }

    /// Görüntüleme listesine öğe ekler.
    ///
    /// Görünmez isteğe bağlı içerik bölümlerinde çizim çıktısı üretilmez.
    fn push_display(&mut self, item: DisplayItem) {
        if self.hidden_depth > 0 {
            return;
        }
        self.display.push(item);
    }

    /// İşaretli içerik bölümünün gizli olup olmadığını belirler.
    ///
    /// `BDC` özelliği bir OCG'ye (`/OC`) bağlıysa ve o grup görünmezse
    /// bölüm gizlidir.
    fn marked_section_is_hidden(&self, operation: &Operation) -> bool {
        if self.visible_ocgs.is_none() && self.optional_content.is_none() {
            return false;
        }
        // `BDC` özellik listesi: ya satır içi sözlük ya da `/Properties`
        // kaynağındaki bir ad (dolaylı OCG/OCMD referansı).
        let ocg_number = operation.operands.iter().find_map(|operand| match operand {
            PdfObject::Dictionary(dict) => self.ocg_number_from_dict(dict),
            PdfObject::Name(name) => match self.resources.properties.get(name) {
                Some(PdfObject::Reference(number, _)) => Some(*number),
                Some(PdfObject::Dictionary(dict)) => self.ocg_number_from_dict(dict),
                _ => None,
            },
            _ => None,
        });
        let Some(number) = ocg_number else {
            return false;
        };
        // OCMD ise `/P` politikası uygulanır; OCG ise doğrudan görünürlüğe
        // bakılır.
        if let Some(state) = &self.optional_content {
            if state.commands.contains_key(&number) {
                return !state.is_ocmd_visible(number);
            }
        }
        match &self.visible_ocgs {
            Some(visible) => !visible.contains(&number),
            None => false,
        }
    }

    /// Özellik listesindeki isteğe bağlı içerik grubunun nesne numarasını bulur.
    fn ocg_number_from_dict(
        &self,
        dict: &std::collections::BTreeMap<String, PdfObject>,
    ) -> Option<u32> {
        match dict.get("OC") {
            Some(PdfObject::Reference(number, _)) => Some(*number),
            // `/OC` bir ad ise (yapısal eleman biçimi) `/Properties` içinde
            // aranır.
            Some(PdfObject::Name(name)) => match self.resources.properties.get(name) {
                Some(PdfObject::Reference(number, _)) => Some(*number),
                _ => None,
            },
            _ => None,
        }
    }

    /// Kırpma yolunu görüntüleme listesine ekler.
    ///
    /// Kırpma yolu grafik durumunun parçasıdır: `q` ile kaydedilir, `Q` ile
    /// geri yüklenir. Yeni kırpma yolu, mevcut kırpma ile *kesişim* olarak
    /// belirlenir (ISO 32000-1, 8.5.3).
    fn clip(&mut self, winding: WindingRule) {
        if !self.path.is_empty() {
            let path = self.path.transformed(self.stack.current().ctm);
            self.stack.current_mut().clip = Some(crate::content::state::ClipPath {
                path: path.clone(),
                winding,
            });
            self.push_display(DisplayItem::ClipPath { path, winding });
        }
    }

    /// Mevcut yolu mevcut dolgu rengiyle doldurur.
    fn fill_path(&mut self, winding: WindingRule) {
        if self.path.is_empty() {
            return;
        }
        let state = self.stack.current();
        let path = self.path.transformed(state.ctm);
        let color = state.fill_color.clone();
        let alpha = state.fill_alpha;
        let blend_mode = state.blend_mode;
        // Desen dolgusu (ISO 32000-1, 8.7.4): `scn` ile seçilen desen
        // dolgu yerine kullanılır.
        if let crate::content::color::Color::Pattern(name) = &color {
            if self.push_pattern_fill(name, &path, winding, alpha, blend_mode) {
                self.path.clear();
                return;
            }
        }
        self.push_display(DisplayItem::FillPath {
            path,
            color,
            winding,
            alpha,
            blend_mode,
        });
        self.path.clear();
    }

    /// Desenle dolgu üretir; desen bulunamazsa `false` döner.
    ///
    /// Döşeme deseni (PatternType 1) için hücre içeriği ayrı bir yorumlayıcı
    /// ile çözümlenir ve `DisplayItem::PatternTiling` olarak bildirilir.
    /// Gölgeleme deseni (PatternType 2) `DisplayItem::PatternShading` olarak
    /// bildirilir.
    fn push_pattern_fill(
        &mut self,
        name: &str,
        path: &Path,
        winding: WindingRule,
        alpha: f64,
        blend_mode: BlendMode,
    ) -> bool {
        let Some(pattern) = self.resources.patterns.get(name).cloned() else {
            return false;
        };
        if pattern.is_shading() {
            let Some(shading) = pattern.shading.clone() else {
                return false;
            };
            self.push_display(DisplayItem::PatternShading {
                name: name.to_string(),
                dict: shading,
                path: path.clone(),
                matrix: self.stack.current().ctm,
                color_space: self.stack.current().fill_color_space.clone(),
                alpha,
                blend_mode,
            });
            return true;
        }
        if pattern.is_tiling() {
            // Hücre içeriği, desen uzayında (kimlik dönüşümle) yorumlanır;
            // döşeme kaydırma motor tarafından uygulanır.
            let mut cell_interpreter = ContentInterpreter::new(pattern.resources.clone());
            if let Some(provider) = self.font_provider {
                cell_interpreter = cell_interpreter.with_font_provider(provider);
            }
            let Ok(cell) = cell_interpreter.interpret(&pattern.content) else {
                return false;
            };
            self.push_display(DisplayItem::PatternTiling {
                name: name.to_string(),
                cell,
                bbox: pattern.bbox,
                x_step: pattern.x_step,
                y_step: pattern.y_step,
                matrix: pattern.matrix,
                current_ctm: self.stack.current().ctm,
                path: path.clone(),
                winding,
                alpha,
                blend_mode,
            });
            return true;
        }
        false
    }

    /// Mevcut yolu aynı anda hem doldurur hem çizer (`B`, `b` ve `B*`, `b*`).
    ///
    /// İki işlem aynı yol üzerinde çalışır; dolgu yolunun temizlenmesi
    /// anahat için yolu yok eder, bu yüzden tek kopya iki öğeye de kullanılır.
    fn fill_and_stroke_path(&mut self, winding: WindingRule) {
        if self.path.is_empty() {
            return;
        }
        let state = self.stack.current();
        let path = self.path.transformed(state.ctm);
        let fill_color = state.fill_color.clone();
        let stroke_color = state.stroke_color.clone();
        let style = state.stroke_style.clone();
        let fill_alpha = state.fill_alpha;
        let stroke_alpha = state.stroke_alpha;
        let blend_mode = state.blend_mode;
        self.push_display(DisplayItem::FillPath {
            path: path.clone(),
            color: fill_color,
            winding,
            alpha: fill_alpha,
            blend_mode,
        });
        self.push_display(DisplayItem::StrokePath {
            path,
            color: stroke_color,
            style,
            alpha: stroke_alpha,
            blend_mode,
        });
        self.path.clear();
    }

    /// Mevcut yolu mevcut anahat parametreleriyle çizer.
    fn stroke_path(&mut self) {
        if self.path.is_empty() {
            return;
        }
        let state = self.stack.current();
        let path = self.path.transformed(state.ctm);
        let color = state.stroke_color.clone();
        let style = state.stroke_style.clone();
        let alpha = state.stroke_alpha;
        let blend_mode = state.blend_mode;
        self.push_display(DisplayItem::StrokePath {
            path,
            color,
            style,
            alpha,
            blend_mode,
        });
        self.path.clear();
    }

    /// `gs` genişletilmiş grafik durumunun parametrelerini uygular.
    fn apply_ext_g_state(&mut self, operation: &Operation) {
        let Some(PdfObject::Name(name)) = operation.operands.first() else {
            return;
        };
        let Some(ext_state) = self.resources.graphics_state(name) else {
            self.display
                .non_fatal_errors
                .push(format!("bulunamayan ExtGState: {}", name));
            return;
        };
        let values = ext_state.clone();
        let Some(dict) = values.as_dict() else {
            return;
        };
        let state = self.stack.current_mut();
        if let Some(lw) = dict.get("LW").and_then(PdfObject::as_real) {
            state.stroke_style.line_width = lw;
        }
        if let Some(lc) = dict.get("LC").and_then(PdfObject::as_int) {
            state.stroke_style.line_cap = LineCap::from_int(lc);
        }
        if let Some(lj) = dict.get("LJ").and_then(PdfObject::as_int) {
            state.stroke_style.line_join = LineJoin::from_int(lj);
        }
        if let Some(ml) = dict.get("ML").and_then(PdfObject::as_real) {
            state.stroke_style.miter_limit = ml;
        }
        if let Some(PdfObject::Array(pattern)) = dict.get("D") {
            if let Some(PdfObject::Array(entries)) = pattern.first() {
                let dashes: Vec<f64> = entries.iter().filter_map(|v| v.as_real()).collect();
                let phase = pattern.get(1).and_then(PdfObject::as_real).unwrap_or(0.0);
                state.stroke_style.dash_pattern = dashes;
                state.stroke_style.dash_phase = phase;
            }
        }
        // Saydamlık ve blend modu `/D` bloğundan BAĞIMSIZ olarak okunmalıdır
        // (ISO 32000-1 Bölüm 8.9.2, Tablo 58).
        if let Some(alpha) = dict.get("ca").and_then(PdfObject::as_real) {
            state.fill_alpha = alpha.clamp(0.0, 1.0);
        }
        if let Some(alpha) = dict.get("CA").and_then(PdfObject::as_real) {
            state.stroke_alpha = alpha.clamp(0.0, 1.0);
        }
        if let Some(mode) = dict.get("BM").and_then(PdfObject::as_name) {
            state.blend_mode = BlendMode::from_name(mode);
        }
    }

    /// `SC`/`SCN` ve `sc`/`scn` için bileşenleri mevcut operatörden renge çevirir.
    fn set_color_from_operands(&mut self, operation: &Operation, stroke: bool) {
        let space = if stroke {
            self.stack.current().stroke_color_space.clone()
        } else {
            self.stack.current().fill_color_space.clone()
        };
        // `scn`/`SCN` son operandı desen adı olabilir (ISO 32000-1 Bölüm 8.7.4.1).
        // Pattern uzayında bu ad renk yerine desen seçimi yapar.
        let pattern_name = operation
            .operands
            .iter()
            .rev()
            .find_map(|value| value.as_name())
            .map(|name| name.to_string());
        let values: Vec<f64> = operation
            .operands
            .iter()
            .filter_map(|value| value.as_real())
            .collect();

        let color = if let Some(name) = pattern_name {
            Some(Color::Pattern(name))
        } else {
            Color::from_components(&space, &values)
        };
        if let Some(color) = color {
            let state = self.stack.current_mut();
            if stroke {
                state.stroke_color = color;
            } else {
                state.fill_color = color;
            }
        }
    }

    /// İçerik akışındaki renk uzayı ismini çözümler.
    fn resolve_color_space(&self, name: &str) -> ColorSpace {
        match self.resources.color_space(name) {
            Some(object) => ColorSpace::from_object(object)
                .unwrap_or_else(|| ColorSpace::Unknown(name.to_string())),
            None => ColorSpace::from_name(name),
        }
    }

    /// Dizeyi metin nesnesine işler.
    fn show_string(&mut self, bytes: &[u8]) {
        let Some(mut text) = self.text.take() else {
            return;
        };
        let text_state = self.stack.current().text_state.clone();
        // Glyph rengi, glyph'in çizildiği andaki grafik durumundan alınır
        // (ISO 32000-1 Bölüm 9.4): metin ortasında renk değişebilir.
        let fill_color = self.stack.current().fill_color.clone();
        let stroke_color = self.stack.current().stroke_color.clone();
        let font_name = text.font_name.clone();
        let provider = self.font_provider;
        let multibyte = provider.is_some_and(|p| p.is_multibyte(&font_name));
        let mut i = 0;
        while i < bytes.len() {
            let (code, consumed) = if multibyte && i + 1 < bytes.len() {
                (((bytes[i] as u32) << 8) | bytes[i + 1] as u32, 2)
            } else {
                (bytes[i] as u32, 1)
            };
            let width = provider
                .and_then(|p| p.char_width(&font_name, code))
                .unwrap_or_else(default_width_1000);
            let advance = text_state.advance_width(code, width, is_space_code(code));
            let outline = self
                .font_provider
                .and_then(|provider| provider.glyph_path(&font_name, code));
            text.show_char(
                code,
                width,
                advance,
                outline,
                fill_color.clone(),
                stroke_color.clone(),
            );
            i += consumed;
        }
        self.text = Some(text);
    }

    /// `TJ` dizisini işler: dizeler ve sayısal ayarlamalar.
    fn show_array(&mut self, items: &[PdfObject]) {
        for item in items {
            match item {
                PdfObject::String(bytes) => self.show_string(bytes),
                PdfObject::Integer(value) => {
                    let adjustment = -(*value as f64) / 1000.0;
                    if let Some(text) = self.text.as_mut() {
                        text.adjust(adjustment);
                    }
                }
                PdfObject::Real(value) => {
                    let adjustment = -(*value) / 1000.0;
                    if let Some(text) = self.text.as_mut() {
                        text.adjust(adjustment);
                    }
                }
                _ => {}
            }
        }
    }

    /// Metin nesnesini sonlandırıp görüntüleme listesine ekler.
    fn finish_text(&mut self) {
        if let Some(text) = self.text.take() {
            if !text.chars.is_empty() {
                let run = text.finish();
                self.push_display(DisplayItem::Text { run });
            }
        }
    }
}

/// Operatör yığınından `index` numaralı sayısal operandı döndürür.
fn operand_number(operands: &[PdfObject], index: usize) -> Option<f64> {
    operands.get(index).and_then(PdfObject::as_real)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::state::BlendMode;
    use std::collections::BTreeMap;

    fn interpret(stream: &str) -> DisplayList {
        ContentInterpreter::without_resources()
            .interpret(stream.as_bytes())
            .unwrap()
    }

    #[test]
    fn empty_stream_yields_empty_display() {
        let display = interpret("");
        assert!(display.is_empty());
    }

    #[test]
    fn indexed_resource_color_space_is_applied() {
        let mut resources = Resources::default();
        resources.color_spaces.insert(
            "CS0".into(),
            PdfObject::Array(vec![
                PdfObject::Name("Indexed".into()),
                PdfObject::Name("DeviceRGB".into()),
                PdfObject::Integer(1),
                PdfObject::String(vec![255, 0, 0, 0, 255, 0]),
            ]),
        );
        let display = ContentInterpreter::new(resources)
            .interpret(b"/CS0 cs 1 sc 0 0 10 10 re f")
            .unwrap();
        match &display.items[0] {
            DisplayItem::FillPath { color, .. } => {
                assert_eq!(*color, Color::Rgb(0.0, 1.0, 0.0));
            }
            other => panic!("FillPath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn rectangle_fill_produces_fill_item() {
        let display = interpret("0 0 100 50 re f");
        assert_eq!(display.len(), 1);
        match &display.items[0] {
            DisplayItem::FillPath {
                path,
                color,
                winding,
                ..
            } => {
                assert_eq!(path.bounding_box(), Some([0.0, 0.0, 100.0, 50.0]));
                assert_eq!(*color, Color::Gray(0.0));
                assert_eq!(*winding, WindingRule::NonZero);
            }
            other => panic!("FillPath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn even_odd_fill_uses_even_odd_winding() {
        let display = interpret("0 0 10 10 re f*");
        match &display.items[0] {
            DisplayItem::FillPath { winding, .. } => {
                assert_eq!(*winding, WindingRule::EvenOdd);
            }
            other => panic!("FillPath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn stroke_uses_stroke_style() {
        let display = interpret("2 w 1 J 0 0 1 RG 0 0 10 0 l S");
        match &display.items[0] {
            DisplayItem::StrokePath { color, style, .. } => {
                assert_eq!(*color, Color::Rgb(0.0, 0.0, 1.0));
                assert_eq!(style.line_width, 2.0);
                assert_eq!(style.line_cap, LineCap::Round);
            }
            other => panic!("StrokePath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn close_fill_stroke_produces_two_items() {
        let display = interpret("0 0 m 10 0 l 10 10 l 0 10 l b");
        assert_eq!(display.len(), 2);
        assert!(matches!(display.items[0], DisplayItem::FillPath { .. }));
        assert!(matches!(display.items[1], DisplayItem::StrokePath { .. }));
    }

    #[test]
    fn inline_image_produces_image_item() {
        // ISO 32000-1 Bölüm 8.9.7: satır içi görüntü verisi atılmaz,
        // `DisplayItem::Image` olarak üretilir.
        let display = interpret("BI /W 2 /H 2 /CS /RGB /BPC 8 ID \x01\x02\x03\x04 EI");
        match display
            .items
            .iter()
            .find(|i| matches!(i, DisplayItem::Image { .. }))
        {
            Some(DisplayItem::Image {
                width,
                height,
                data,
                ..
            }) => {
                assert_eq!(*width, 2);
                assert_eq!(*height, 2);
                assert_eq!(data, &vec![1u8, 2, 3, 4]);
            }
            _ => panic!("Image bekleniyordu"),
        }
    }

    #[test]
    fn shading_operator_emits_shading_item() {
        // ISO 32000-1 Bölüm 8.9.8: `sh` operatörü gölgeleme kaynağını kullanır.
        let resources = Resources {
            shadings: [(
                "Sh1".to_string(),
                PdfObject::Dictionary(BTreeMap::from([
                    ("ShadingType".into(), PdfObject::Integer(2)),
                    ("ColorSpace".into(), PdfObject::Name("DeviceRGB".into())),
                ])),
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let mut interpreter = ContentInterpreter::new(resources);
        let display = interpreter.interpret(b"/Sh1 sh").unwrap();
        match &display.items[0] {
            DisplayItem::Shading { name, dict, .. } => {
                assert_eq!(name, "Sh1");
                assert_eq!(dict.get("ShadingType").and_then(PdfObject::as_int), Some(2));
            }
            other => panic!("Shading bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn scn_pattern_name_selects_pattern_color() {
        // ISO 32000-1 Bölüm 8.7.4.1: `scn` son operandı desen adıdır.
        let display = interpret("/Pattern cs /P1 scn 0 0 10 10 re f");
        match &display.items[0] {
            DisplayItem::FillPath { color, .. } => {
                assert_eq!(*color, Color::Pattern("P1".to_string()));
            }
            other => panic!("FillPath bekleniyordu, {other:?} alındı"),
        }
    }

    /// Döşeme deseni (PatternType 1) dolgu üretmeli.
    #[test]
    fn tiling_pattern_produces_pattern_fill() {
        let pattern = crate::content::pattern::PatternResource {
            pattern_type: 1,
            bbox: [0.0, 0.0, 10.0, 10.0],
            x_step: 10.0,
            y_step: 10.0,
            matrix: crate::content::matrix::Matrix::IDENTITY,
            paint_type: 1,
            content: b"0 0 10 10 re f".to_vec(),
            resources: Resources::default(),
            shading: None,
        };
        let resources = Resources {
            patterns: [("P1".to_string(), pattern)].into_iter().collect(),
            ..Default::default()
        };
        let mut interpreter = ContentInterpreter::new(resources);
        let display = interpreter
            .interpret(b"/Pattern cs /P1 scn 0 0 20 20 re f")
            .unwrap();
        assert!(
            display
                .items
                .iter()
                .any(|item| matches!(item, DisplayItem::PatternTiling { .. })),
            "PatternTiling bekleniyordu: {:?}",
            display.items
        );
    }

    /// Gölgeleme deseni (PatternType 2) dolgu üretmeli.
    #[test]
    fn shading_pattern_produces_pattern_fill() {
        let mut shading = BTreeMap::new();
        shading.insert("ShadingType".to_string(), PdfObject::Integer(2));
        let pattern = crate::content::pattern::PatternResource {
            pattern_type: 2,
            matrix: crate::content::matrix::Matrix::IDENTITY,
            shading: Some(shading),
            ..Default::default()
        };
        let resources = Resources {
            patterns: [("P2".to_string(), pattern)].into_iter().collect(),
            ..Default::default()
        };
        let mut interpreter = ContentInterpreter::new(resources);
        let display = interpreter
            .interpret(b"/Pattern cs /P2 scn 0 0 20 20 re f")
            .unwrap();
        assert!(
            display
                .items
                .iter()
                .any(|item| matches!(item, DisplayItem::PatternShading { .. })),
            "PatternShading bekleniyordu: {:?}",
            display.items
        );
    }

    /// Görünmez OCG'ye bağlı işaretli içerik çizilmemeli.
    #[test]
    fn hidden_ocg_section_is_not_drawn() {
        // OCG nesne numarası 7 görünmez kabul ediliyor.
        let mut properties = BTreeMap::new();
        properties.insert("OC".to_string(), PdfObject::Reference(7, 0));
        let resources = Resources {
            properties: [("MC1".to_string(), PdfObject::Dictionary(properties))]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let mut visible = std::collections::HashSet::new();
        visible.insert(9);

        let mut interpreter = ContentInterpreter::new(resources).with_visible_ocgs(Some(visible));
        let display = interpreter
            .interpret(b"/OC /MC1 BDC 0 0 10 10 re f EMC")
            .unwrap();
        assert!(
            display.items.is_empty(),
            "görünmez OCG içeriği çizilmemeliydi: {:?}",
            display.items
        );
    }

    /// Görünür OCG'ye bağlı işaretli içerik çizilmeli.
    #[test]
    fn visible_ocg_section_is_drawn() {
        let mut properties = BTreeMap::new();
        properties.insert("OC".to_string(), PdfObject::Reference(7, 0));
        let resources = Resources {
            properties: [("MC1".to_string(), PdfObject::Dictionary(properties))]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let mut visible = std::collections::HashSet::new();
        visible.insert(7);

        let mut interpreter = ContentInterpreter::new(resources).with_visible_ocgs(Some(visible));
        let display = interpreter
            .interpret(b"/OC /MC1 BDC 0 0 10 10 re f EMC")
            .unwrap();
        assert_eq!(display.len(), 1);
    }

    /// İşaretli içerik operatörleri tanınmalı (hata üretmemeli).
    #[test]
    fn marked_content_operators_are_recognized() {
        let display = interpret("/P BMC 0 0 10 10 re f EMC");
        assert!(display.non_fatal_errors.is_empty());
        assert_eq!(display.len(), 1);
    }

    #[test]
    fn ctm_translates_path() {
        let display = interpret("1 0 0 1 10 20 cm 0 0 5 5 re f");
        assert_eq!(display.len(), 1);
        match &display.items[0] {
            DisplayItem::FillPath { path, .. } => {
                assert_eq!(
                    path.segments()[0],
                    crate::content::path::PathSegment::MoveTo { x: 10.0, y: 20.0 }
                );
            }
            other => panic!("FillPath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn text_run_is_collected() {
        let display = interpret("BT /F1 12 Tf 10 720 Td (Merhaba) Tj ET");
        assert_eq!(display.len(), 1);
        match &display.items[0] {
            DisplayItem::Text { run } => {
                assert_eq!(run.font_name, "F1");
                assert_eq!(run.font_size, 12.0);
                assert_eq!(run.chars.len(), 7);
                assert_eq!(run.chars[0].x, 10.0);
                assert_eq!(run.chars[0].y, 720.0);
            }
            other => panic!("Text bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn text_glyphs_capture_current_fill_color() {
        // ISO 32000-1 Bölüm 9.4: glyph rengi, glyph'in çizildiği andaki
        // grafik durumundaki dolgu rengidir.
        let display = interpret("1 0 0 rg BT /F1 12 Tf 0 0 Td (A) Tj ET");
        match &display.items[0] {
            DisplayItem::Text { run } => {
                assert_eq!(run.chars[0].color, Color::Rgb(1.0, 0.0, 0.0));
            }
            other => panic!("Text bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn text_glyphs_capture_color_change_mid_run() {
        // Metin bloğunun ortasında renk değişebilir; her glyph kendi
        // rengini taşımalıdır. (`TJ` dizisi yalnızca dize/sayı içerir,
        // operatör içeremez; bu yüzden iki ayrı `Tj` kullanılır.)
        let display = interpret("BT /F1 12 Tf 0 0 Td (A) Tj 1 0 0 rg (B) Tj ET");
        match &display.items[0] {
            DisplayItem::Text { run } => {
                assert_eq!(run.chars.len(), 2);
                assert_eq!(run.chars[0].color, Color::Gray(0.0));
                assert_eq!(run.chars[1].color, Color::Rgb(1.0, 0.0, 0.0));
            }
            other => panic!("Text bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn ext_gstate_applies_alpha_and_blend_mode_without_dash() {
        // `ca`/`CA`/`BM` bağımsız olarak uygulanmalıdır; `/D` (dash)
        // bloğunun içine gömülmemelidir (ISO 32000-1 Bölüm 8.9.2).
        let resources = Resources {
            graphics_states: [(
                "GS1".to_string(),
                PdfObject::Dictionary(BTreeMap::from([
                    ("ca".into(), PdfObject::Real(0.25)),
                    ("CA".into(), PdfObject::Real(0.5)),
                    ("BM".into(), PdfObject::Name("Multiply".into())),
                ])),
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let mut interpreter = ContentInterpreter::new(resources);
        let display = interpreter.interpret(b"/GS1 gs 0 0 10 10 re f").unwrap();

        match &display.items[0] {
            DisplayItem::FillPath {
                alpha, blend_mode, ..
            } => {
                assert_eq!(*alpha, 0.25);
                assert_eq!(*blend_mode, BlendMode::Multiply);
            }
            other => panic!("FillPath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn ext_gstate_dash_pattern_still_applies() {
        let resources = Resources {
            graphics_states: [(
                "GS2".to_string(),
                PdfObject::Dictionary(BTreeMap::from([(
                    "D".into(),
                    PdfObject::Array(vec![
                        PdfObject::Array(vec![PdfObject::Real(3.0), PdfObject::Real(2.0)]),
                        PdfObject::Real(1.0),
                    ]),
                )])),
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let mut interpreter = ContentInterpreter::new(resources);
        let display = interpreter.interpret(b"/GS2 gs 0 0 10 10 re S").unwrap();

        match &display.items[0] {
            DisplayItem::StrokePath { style, .. } => {
                assert_eq!(style.dash_pattern, vec![3.0, 2.0]);
                assert_eq!(style.dash_phase, 1.0);
            }
            other => panic!("StrokePath bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn tj_array_adjusts_spacing() {
        let display = interpret("BT /F1 12 Tf 0 0 Td [(AB) -1000 (C)] TJ ET");
        match &display.items[0] {
            DisplayItem::Text { run } => {
                assert_eq!(run.codes(), vec![0x41, 0x42, 0x43]);
            }
            other => panic!("Text bekleniyordu, {other:?} alındı"),
        }
    }

    #[test]
    fn clip_creates_clip_item() {
        let display = interpret("0 0 100 100 re W n");
        assert_eq!(display.len(), 1);
        assert!(matches!(display.items[0], DisplayItem::ClipPath { .. }));
    }

    /// `Q` operatörü, kırpma yolu grafik durumunun parçası olduğundan geri
    /// yüklenen kırpma yolunu bildirmelidir.
    #[test]
    fn q_q_restores_clip_path() {
        // q ... 0 0 50 50 re W ... Q -> kırpma geri yüklenir (RestoreClip).
        let display = interpret("q 0 0 50 50 re W n Q");
        assert!(
            display
                .items
                .iter()
                .any(|item| matches!(item, DisplayItem::RestoreClip { clip: None })),
            "RestoreClip bekleniyordu: {:?}",
            display.items
        );
    }

    /// Kırpma değişmediğinde `Q` ek bir öğe üretmemelidir.
    #[test]
    fn q_without_clip_change_emits_no_restore_item() {
        let display = interpret("q 1 0 0 1 0 0 cm Q");
        assert!(
            !display
                .items
                .iter()
                .any(|item| matches!(item, DisplayItem::RestoreClip { .. })),
            "kırpma değişmediği için RestoreClip üretilmemeliydi"
        );
    }

    /// Kırpma yolu `q` ile kaydedilir, `Q` ile geri yüklenir.
    #[test]
    fn clip_is_saved_and_restored_with_graphics_state() {
        let display = interpret("q 0 0 50 50 re W n Q 0 0 10 10 re W n");
        // İlk kırpma + geri yükleme + ikinci kırpma.
        let restores = display
            .items
            .iter()
            .filter(|item| matches!(item, DisplayItem::RestoreClip { .. }))
            .count();
        assert_eq!(restores, 1);
    }

    #[test]
    fn xobject_call_is_recorded() {
        let display = interpret("/Im1 Do");
        assert!(matches!(
            &display.items[0],
            DisplayItem::XObject { name, .. } if name == "Im1"
        ));
    }

    #[test]
    fn unknown_operator_is_reported_not_fatal() {
        let display = interpret("Xz 1 2 3");
        assert!(display.is_empty());
        assert_eq!(display.non_fatal_errors.len(), 1);
    }

    #[test]
    fn color_space_and_color_commands() {
        let display = interpret("1 0 0 RG 0 0 1 rg 0 0 10 0 l S");
        match &display.items[0] {
            DisplayItem::StrokePath { color, .. } => {
                assert_eq!(*color, Color::Rgb(1.0, 0.0, 0.0));
            }
            other => panic!("StrokePath bekleniyordu, {other:?} alındı"),
        }
    }
}
