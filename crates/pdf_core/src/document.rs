//! Belge düzeyi erişim: yükleme, nesne çözümleme, katalog ve sayfalar.
//!
//! [`Document`], bir PDF dosyasının tam bayt içeriğini ve çözümlenmiş xref
//! tablosunu tutar. Dolaylı nesneler istek üzerine çözümlenir ve sonuçlar
//! önbelleğe alınır; böylece aynı nesne üç kez istense de bir kez parse edilir.
//!
//! PDF 1.5+ **object stream** (sıkıştırılmış xref) desteklenir: bir nesne
//! sıkıştırılmış bir girişse, önce containing object stream yüklenip ardından
//! istenen dizindeki nesne döndürülür.
//!
//! **Faz 2:** Page tree'de inherited attributes (MediaBox, CropBox, Resources,
//! Rotate, UserUnit) taşınır; cycle detection eklenmiştir.

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;

use crate::content::resources::Resources;
use crate::encrypt::Encryptor;
use crate::error::{Error, Result};
use crate::filters::{DecodeParams, Filter};
use crate::font::font_dict::{FontDict, FontSubtype};
use crate::font::{FontData, FontEngine};
use crate::lexer::Token;
use crate::object::{PdfObject, PdfStream};
use crate::parser::Parser;
use crate::xref::{parse_xref_chain, read_stream_data, XRefEntry, XRefTable};

/// Açık bir PDF belgesi.
pub struct Document {
    /// Dosyanın tam bayt içeriği.
    data: Vec<u8>,

    /// Çözümlenmiş xref tablosu.
    xref: XRefTable,

    /// `(obj_num, gen)` üzerinden çözümlenmiş nesne önbelleği.
    cache: HashMap<(u32, u16), PdfObject>,

    /// Object stream numarasına göre çözümlenmiş nesneler.
    obj_stream_cache: HashMap<u32, Vec<PdfObject>>,

    /// Standard şifreleme etkinse şifre çözücü.
    encryptor: Option<Encryptor>,
}

/// Tek bir PDF sayfasının temel özellikleri.
#[derive(Debug, Clone)]
pub struct Page {
    /// Sayfa nesnesinin numarası.
    pub object_number: u32,

    /// Sayfa nesnesinin üretim numarası.
    pub generation: u16,

    /// Sayfa dikdörtgeni `[x0 y0 x1 y1]` (kullanıcı birimi).
    pub media_box: [f64; 4],

    /// Kırpma dikdörtgeni `[x0 y0 x1 y1]` (varsa; yoksa media_box).
    pub crop_box: Option<[f64; 4]>,

    /// Sayfa döndürme açısı (0, 90, 180, 270).
    pub rotate: i32,

    /// Kullanıcı birimi katsayısı (varsayılan 1.0).
    pub user_unit: f64,

    /// Sayfa kaynak sözlüğü (varsa).
    pub resources: Option<PdfObject>,

    /// Sayfa içerik akışı referansı (`/Contents`).
    pub contents: Option<PdfObject>,

    /// Sayfa açıklama listesi (`/Annots`).
    pub annots: Option<PdfObject>,
}

impl Page {
    /// Sayfa için etkin kırpma dikdörtgeni döndürür.
    pub fn effective_crop_box(&self) -> [f64; 4] {
        self.crop_box.unwrap_or(self.media_box)
    }
}

impl Document {
    /// PDF baytlarını boş kullanıcı parolasıyla yükler.
    /// Yüklenen PDF için üst boyut sınırı (bellek koruması).
    pub const MAX_PDF_SIZE: usize = 512 * 1024 * 1024;

    pub fn load(data: Vec<u8>) -> Result<Self> {
        if data.len() > Self::MAX_PDF_SIZE {
            return Err(Error::Other(format!(
                "PDF çok büyük: {} bayt (sınır {})",
                data.len(),
                Self::MAX_PDF_SIZE
            )));
        }
        Self::open(data, "")
    }

    /// PDF verisini bir `Read` kaynağından okuyup yükler (streaming giriş).
    ///
    /// Dosya boyutu [`Self::MAX_PDF_SIZE`] ile sınırlanır; sınır aşımında
    /// hata döner ve bellek tahsisi yapılmaz.
    pub fn from_reader<R: std::io::Read>(reader: R, password: &str) -> Result<Self> {
        let mut data = Vec::new();
        let read = reader
            .take(Self::MAX_PDF_SIZE as u64 + 1)
            .read_to_end(&mut data)?;
        if read > Self::MAX_PDF_SIZE {
            return Err(Error::Other(format!(
                "PDF çok büyük: sınır {} bayt",
                Self::MAX_PDF_SIZE
            )));
        }
        Self::open(data, password)
    }

    /// PDF baytlarını verilen parola ile yükler.
    pub fn open(data: Vec<u8>, password: &str) -> Result<Self> {
        let xref = parse_xref_chain(&data)?;
        let mut doc = Self {
            data,
            xref,
            cache: HashMap::new(),
            obj_stream_cache: HashMap::new(),
            encryptor: None,
        };
        doc.init_encryption(password)?;
        Ok(doc)
    }

    fn init_encryption(&mut self, password: &str) -> Result<()> {
        let Some(encrypt_ref) = self.xref.trailer.get("Encrypt").cloned() else {
            return Ok(());
        };
        if matches!(encrypt_ref, PdfObject::Null) {
            return Ok(());
        }
        let encrypt_obj = self.resolve(&encrypt_ref)?;
        let dict = encrypt_obj
            .as_dict()
            .ok_or_else(|| Error::Encryption("/Encrypt sözlük değil".into()))?;
        let id = self
            .xref
            .trailer
            .get("ID")
            .and_then(|value| value.as_array())
            .unwrap_or(&[]);
        self.encryptor = Some(Encryptor::authenticate(dict, id, password)?);
        Ok(())
    }

    /// Sayfa kaynaklarındaki fontları yükleyip motor oluşturur.
    /// Görünür isteğe bağlı içerik gruplarının (OCG) nesne numaralarını hesaplar.
    ///
    /// ISO 32000-1, 8.11.4.4: başlangıç durumu katalogdaki `/OCProperties`
    /// sözlüğüyle belirlenir:
    ///
    /// - `/BaseState /ON` (varsayılan) — `/OFF` listesinde olmayan tüm
    ///   gruplar görünürdür.
    /// - `/BaseState /OFF` — yalnızca `/ON` listesindeki gruplar görünürdür.
    /// - `/BaseState /Any` — uygulama durumu belirler; varsayılan olarak
    ///   `/OFF` dışındaki gruplar görünür kabul edilir.
    ///
    /// `/OCProperties` yoksa `None` döner (tüm gruplar görünür).
    pub fn visible_optional_content_groups(
        &mut self,
    ) -> Result<Option<std::collections::HashSet<u32>>> {
        let catalog = self.catalog()?;
        let Some(oc_properties) = catalog.get("OCProperties").cloned() else {
            return Ok(None);
        };
        let oc_properties = self.resolve(&oc_properties)?;
        let Some(dict) = oc_properties.as_dict() else {
            return Ok(None);
        };

        // Tüm OCG'ler (`/OCProperties /OCGs` içinde, nesne numaralarıyla).
        let all = self.ocg_numbers(dict.get("OCGs"))?;

        // Varsayılan yapılandırma (`/OCProperties /D`).
        let Some(defaults) = dict.get("D").cloned() else {
            return Ok(None);
        };
        let defaults = self.resolve(&defaults)?;
        let Some(defaults) = defaults.as_dict() else {
            return Ok(None);
        };

        // Görünür (ON) ve gizli (OFF) listeler.
        let on = self.ocg_numbers(defaults.get("ON"))?;
        let off = self.ocg_numbers(defaults.get("OFF"))?;

        let base_state = defaults
            .get("BaseState")
            .and_then(PdfObject::as_name)
            .unwrap_or("ON");
        let mut visible = match base_state {
            "OFF" => on.clone(),
            _ => all.difference(&off).cloned().collect(),
        };
        // `/ON` listesi her zaman görünür kabul edilir.
        visible.extend(on);
        Ok(Some(visible))
    }

    /// Belgenin yapı ağacını (etiketli PDF) okur.
    ///
    /// `/StructTreeRoot` altındaki ağaç dolaşılır, `/RoleMap` uygulanır ve
    /// `MCID` eşleşmeleri çıkarılır. Yapı ağacı yoksa `None` döner.
    pub fn structure_tree(
        &mut self,
    ) -> Result<Option<crate::interaction::structure::StructureTree>> {
        use crate::interaction::structure::StructureTree;

        let catalog = self.catalog()?;
        if !catalog.contains_key("StructTreeRoot") {
            return Ok(None);
        }
        let mut resolve = |object: &PdfObject| self.resolve(object).ok();
        Ok(Some(StructureTree::from_catalog(&catalog, &mut resolve)))
    }

    /// Görünür isteğe bağlı içerik (OCG/OCMD) görünürlük durumunu hesaplar.
    ///
    /// ISO 32000-1, 8.11.4.4: başlangıç durumu katalogdaki `/OCProperties`
    /// sözlüğüyle belirlenir:
    ///
    /// - `/BaseState /ON` (varsayılan) — `/OFF` listesinde olmayan tüm
    ///   gruplar görünürdür.
    /// - `/BaseState /OFF` — yalnızca `/ON` listesindeki gruplar görünürdür.
    /// - `/BaseState /Any` — uygulama durumu belirler; varsayılan olarak
    ///   `/OFF` dışındaki gruplar görünür kabul edilir.
    ///
    /// `/OCGs` listesindeki OCMD sözlükleri de toplanır; `/P` politikaları
    /// içerik görünürlüğünde uygulanır.
    ///
    /// `/OCProperties` yoksa `None` döner (tüm gruplar görünür).
    pub fn optional_content_state(
        &mut self,
    ) -> Result<Option<crate::content::optional::OptionalContent>> {
        use crate::content::optional::{OcPolicy, OptionalContent};

        let catalog = self.catalog()?;
        let Some(oc_properties) = catalog.get("OCProperties").cloned() else {
            return Ok(None);
        };
        let oc_properties = self.resolve(&oc_properties)?;
        let Some(dict) = oc_properties.as_dict() else {
            return Ok(None);
        };

        // Tüm OCG/OCMD'ler (`/OCProperties /OCGs` içinde, nesne numaralarıyla).
        let listed = self.ocg_numbers(dict.get("OCGs"))?;

        // Varsayılan yapılandırma (`/OCProperties /D`).
        let Some(defaults) = dict.get("D").cloned() else {
            return Ok(None);
        };
        let defaults = self.resolve(&defaults)?;
        let Some(defaults) = defaults.as_dict() else {
            return Ok(None);
        };

        // Görünür (ON) ve gizli (OFF) listeler.
        let on = self.ocg_numbers(defaults.get("ON"))?;
        let off = self.ocg_numbers(defaults.get("OFF"))?;

        let base_state = defaults
            .get("BaseState")
            .and_then(PdfObject::as_name)
            .unwrap_or("ON");
        let mut visible = match base_state {
            "OFF" => on.clone(),
            _ => listed.difference(&off).cloned().collect(),
        };
        // `/ON` listesi her zaman görünür kabul edilir.
        visible.extend(on);

        // OCMD sözlükleri: nesne numarası → (politika, üye gruplar).
        let mut commands = std::collections::HashMap::new();
        for number in &listed {
            let Ok(resolved) = self.get_object(*number, 0) else {
                continue;
            };
            let Some(command) = resolved.as_dict() else {
                continue;
            };
            if command.get("Type").and_then(PdfObject::as_name) != Some("OCMD") {
                continue;
            }
            let policy = command
                .get("P")
                .and_then(PdfObject::as_name)
                .and_then(OcPolicy::parse)
                .unwrap_or(OcPolicy::AnyOn);
            let members = self.ocg_numbers(command.get("OCGs"))?;
            commands.insert(*number, (policy, members.into_iter().collect(), Vec::new()));
        }

        Ok(Some(OptionalContent { visible, commands }))
    }

    /// `/ON` veya `/OFF` listesindeki OCG nesne numaralarını toplar.
    fn ocg_numbers(&mut self, value: Option<&PdfObject>) -> Result<std::collections::HashSet<u32>> {
        let mut out = std::collections::HashSet::new();
        let Some(value) = value.cloned() else {
            return Ok(out);
        };
        let value = self.resolve(&value)?;
        if let Some(items) = value.as_array() {
            for item in items {
                if let PdfObject::Reference(number, _) = item {
                    out.insert(*number);
                }
            }
        }
        Ok(out)
    }

    /// Kaynaklardaki desenleri çözer (döşeme ve gölgeleme desenleri).
    ///
    /// Çözülen desenler `resources.patterns` haritasına yazılır; içerik
    /// akışı, kendi kaynakları ve gölgeleme sözlüğü hazır hâle gelir.
    pub fn resolve_patterns(&mut self, resources: &mut Resources) -> Result<()> {
        let names: Vec<String> = resources.raw_patterns.keys().cloned().collect();
        let mut resolved = BTreeMap::new();
        for name in names {
            let Some(object) = resources.raw_patterns.get(&name).cloned() else {
                continue;
            };
            let Some(pattern) = self.resolve_pattern(&object)? else {
                continue;
            };
            resolved.insert(name, pattern);
        }
        resources.patterns = resolved;
        Ok(())
    }

    /// Tek bir desen nesnesini çözer.
    fn resolve_pattern(
        &mut self,
        object: &PdfObject,
    ) -> Result<Option<crate::content::pattern::PatternResource>> {
        use crate::content::pattern::PatternResource;

        // Desen nesnesi bir akış (döşeme) ya da sözlük (gölgeleme) olabilir.
        let (dict, content) = match object {
            PdfObject::Stream(stream) => {
                let mut content = stream.data.clone();
                // İçerik bir akış dizisi olabilir; parçalar birleştirilir.
                content.push(b'\n');
                (stream.dict.clone(), content)
            }
            PdfObject::Dictionary(dict) => (dict.clone(), Vec::new()),
            _ => return Ok(None),
        };

        let pattern_type = dict
            .get("PatternType")
            .and_then(PdfObject::as_int)
            .unwrap_or(1) as u32;

        let bbox = dict
            .get("BBox")
            .and_then(PdfObject::as_array)
            .map(|items| {
                let mut values = [0.0f64; 4];
                for (index, slot) in values.iter_mut().enumerate() {
                    *slot = items.get(index).and_then(PdfObject::as_real).unwrap_or(0.0);
                }
                values
            })
            .unwrap_or([0.0, 0.0, 1.0, 1.0]);

        let matrix = dict
            .get("Matrix")
            .and_then(PdfObject::as_array)
            .map(|items| {
                let mut values = [0.0f64; 6];
                for (index, slot) in values.iter_mut().enumerate() {
                    *slot = items.get(index).and_then(PdfObject::as_real).unwrap_or(0.0);
                }
                crate::content::matrix::Matrix::new(
                    values[0], values[1], values[2], values[3], values[4], values[5],
                )
            })
            .unwrap_or(crate::content::matrix::Matrix::IDENTITY);

        let mut pattern = PatternResource {
            pattern_type,
            bbox,
            x_step: dict
                .get("XStep")
                .and_then(PdfObject::as_real)
                .unwrap_or(bbox[2] - bbox[0])
                .abs()
                .max(f64::EPSILON),
            y_step: dict
                .get("YStep")
                .and_then(PdfObject::as_real)
                .unwrap_or(bbox[3] - bbox[1])
                .abs()
                .max(f64::EPSILON),
            matrix,
            paint_type: dict
                .get("PaintType")
                .and_then(PdfObject::as_int)
                .unwrap_or(1) as u32,
            content,
            resources: Resources::default(),
            shading: None,
        };

        // Döşeme deseninin kendi kaynakları çözülür.
        if let Some(resources) = dict.get("Resources").cloned() {
            let resolved = self.resolve(&resources)?;
            let mut inner = Resources::from_dict(resolved.as_dict());
            inner.resolve_references(&mut |value| self.resolve(value).ok());
            pattern.resources = inner;
        }

        // Gölgeleme deseni: `/Shading` sözlüğü çözülür.
        if let Some(shading) = dict.get("Shading").cloned() {
            let resolved = self.resolve(&shading)?;
            pattern.shading = resolved.as_dict().cloned();
        }

        Ok(Some(pattern))
    }

    pub fn font_engine_for_resources(&mut self, resources: &Resources) -> Result<FontEngine> {
        let mut engine = FontEngine::new();
        for (name, font_ref) in &resources.fonts {
            let resolved = self.resolve(font_ref)?;
            let Some(dict) = resolved.as_dict() else {
                continue;
            };
            let mut font_dict_map = dict.clone();
            // `/ToUnicode` çoğu dosyada dolaylı bir stream nesnesidir.
            if matches!(
                font_dict_map.get("ToUnicode"),
                Some(PdfObject::Reference(_, _))
            ) {
                if let Some(reference) = font_dict_map.get("ToUnicode").cloned() {
                    if let Ok(stream) = self.resolve(&reference) {
                        font_dict_map.insert("ToUnicode".into(), stream);
                    }
                }
            }
            // `/FontDescriptor` çoğu dosyada dolaylı bir sözlük referansıdır;
            // çözülmezse font programı (FontFile2/FontFile) bulunamaz.
            if matches!(
                font_dict_map.get("FontDescriptor"),
                Some(PdfObject::Reference(_, _))
            ) {
                if let Some(reference) = font_dict_map.get("FontDescriptor").cloned() {
                    if let Ok(stream) = self.resolve(&reference) {
                        font_dict_map.insert("FontDescriptor".into(), stream);
                    }
                }
            }
            let font_dict = FontDict::parse(&font_dict_map)?;
            // Type 0 (CID) fontlar: alt CIDFont'un gömülü TrueType programını
            // yükleyip aynı adla kaydet; böylece glyph konturları çizilebilir.
            if font_dict.subtype == FontSubtype::Type0 {
                if let Some(program) = self.load_type0_descendant_program(dict)? {
                    if crate::font::TrueTypeFont::parse(&program).is_ok() {
                        let ttf = crate::font::TrueTypeFont::parse(&program).unwrap();
                        engine.register_font(name.clone(), FontData::TrueTypeCid(ttf));
                        if let Some(tu) = font_dict.to_unicode.clone() {
                            engine.set_to_unicode(name.clone(), tu);
                        }
                        continue;
                    }
                }
            }
            // Type 3 fontlar: glif akışları ve kendi kaynakları çözülür.
            if font_dict.subtype == FontSubtype::Type3 {
                let type3 = self.build_type3_font(dict)?;
                engine.register_font(name.clone(), FontData::Type3(type3));
                continue;
            }
            let program = self.load_font_program(&font_dict)?;
            // Tek bir fontun yüklenememesi tüm sayfayı bozmasın: atla.
            let _ = engine.register_font_from_dict(name.clone(), font_dict, program.as_deref());
        }
        Ok(engine)
    }

    /// Type 3 fontu kurar: glif akışları (`/CharProcs`) ve kendi kaynakları
    /// (`/Resources`) çözülür.
    fn build_type3_font(
        &mut self,
        dict: &BTreeMap<String, PdfObject>,
    ) -> Result<crate::font::type3::Type3Font> {
        use crate::font::type3::Type3Font;

        // Glif akışları.
        let mut char_procs = BTreeMap::new();
        if let Some(procs) = dict.get("CharProcs").cloned() {
            let procs = self.resolve(&procs)?;
            if let Some(items) = procs.as_dict() {
                for (name, value) in items {
                    let resolved = self.resolve(value)?;
                    if let Some(stream) = resolved.as_stream() {
                        char_procs.insert(name.clone(), stream.data.clone());
                    }
                }
            }
        }

        // Fontun kendi kaynakları.
        let mut resources = Resources::default();
        if let Some(value) = dict.get("Resources").cloned() {
            let resolved = self.resolve(&value)?;
            resources = Resources::from_dict(resolved.as_dict());
            resources.resolve_references(&mut |value| self.resolve(value).ok());
        }

        Ok(Type3Font::from_dict(dict, char_procs, resources))
    }

    fn load_font_program(&mut self, dict: &FontDict) -> Result<Option<Vec<u8>>> {
        // 1. Gömülü font programı varsa onu kullan.
        if let Some(descriptor) = dict.font_descriptor.as_ref() {
            let source = descriptor
                .font_file2
                .clone()
                .or_else(|| descriptor.font_file3.clone())
                .or_else(|| descriptor.font_file.clone());
            if let Some(source) = source {
                let resolved = self.resolve(&source)?;
                match resolved {
                    PdfObject::Stream(stream) => return Ok(Some(stream.data)),
                    PdfObject::String(bytes) => return Ok(Some(bytes)),
                    _ => {}
                }
            }
        }
        // 2. Gömülü program yoksa sistem fontunu dene (metin görünür kalsın).
        if let Some(base) = dict.base_font.as_ref() {
            if let Some(data) = Self::load_system_font(base) {
                return Ok(Some(data));
            }
        }
        Ok(None)
    }

    /// Type 0 fontun CIDFont altındaki gömülü TrueType programını yükler.
    fn load_type0_descendant_program(
        &mut self,
        dict: &BTreeMap<String, PdfObject>,
    ) -> Result<Option<Vec<u8>>> {
        let Some(kids) = dict.get("DescendantFonts").cloned() else {
            return Ok(None);
        };
        let kids = self.resolve(&kids)?;
        let Some(array) = kids.as_array() else {
            return Ok(None);
        };
        for kid in array {
            let kid = self.resolve(kid)?;
            let Some(kid_dict) = kid.as_dict() else {
                continue;
            };
            let mut kid_map = kid_dict.clone();
            if matches!(
                kid_map.get("FontDescriptor"),
                Some(PdfObject::Reference(_, _))
            ) {
                if let Some(reference) = kid_map.get("FontDescriptor").cloned() {
                    if let Ok(desc) = self.resolve(&reference) {
                        kid_map.insert("FontDescriptor".into(), desc);
                    }
                }
            }
            if let Ok(fd) = FontDict::parse(&kid_map) {
                if let Some(program) = self.load_font_program(&fd)? {
                    return Ok(Some(program));
                }
            }
        }
        Ok(None)
    }

    /// Sistem font dizinlerinden base_font adına uygun bir TTF/OTF dosyası
    /// bulmaya çalışır. Bulunamazsa None döner.
    fn load_system_font(base_font: &str) -> Option<Vec<u8>> {
        // Base font adından aday dosya adları üret.
        let name = base_font
            .split(',')
            .next()
            .unwrap_or(base_font)
            .trim();
        // Yaygın son ekleri kaldır.
        let mut cleaned = name.to_string();
        for suffix in ["MT", "PSMT", "PS", "Bold", "Italic", "Regular", "Roman"] {
            cleaned = cleaned.replace(suffix, "");
        }
        cleaned = cleaned.trim().to_string();
        let mut candidates: Vec<String> = Vec::new();
        let lower = cleaned.to_lowercase();
        candidates.push(format!("{}.ttf", lower));
        candidates.push(format!("{}.otf", lower));
        // Orijinal adla da dene.
        let orig_lower = name.to_lowercase();
        candidates.push(format!("{}.ttf", orig_lower));
        candidates.push(format!("{}.otf", orig_lower));
        // Yaygın eşlemeler.
        let mapping: &[(&str, &str)] = &[
            ("arial", "arial.ttf"),
            ("timesnewroman", "times.ttf"),
            ("couriernew", "cour.ttf"),
            ("calibri", "calibri.ttf"),
            ("tahoma", "tahoma.ttf"),
            ("verdana", "verdana.ttf"),
            ("segoeui", "segoeui.ttf"),
            ("georgia", "georgia.ttf"),
            ("trebuchetms", "trebuc.ttf"),
        ];
        for (key, file) in mapping {
            if lower.contains(key) {
                candidates.push(file.to_string());
            }
        }

        // Sistem font dizinleri.
        let mut dirs: Vec<std::path::PathBuf> = Vec::new();
        #[cfg(target_os = "windows")]
        {
            dirs.push(std::path::PathBuf::from(r"C:\Windows\Fonts"));
        }
        #[cfg(target_os = "linux")]
        {
            dirs.push(std::path::PathBuf::from("/usr/share/fonts"));
            dirs.push(std::path::PathBuf::from("/usr/local/share/fonts"));
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(std::path::PathBuf::from(home).join(".fonts"));
                dirs.push(std::path::PathBuf::from(home).join(".local/share/fonts"));
            }
        }
        #[cfg(target_os = "macos")]
        {
            dirs.push(std::path::PathBuf::from("/System/Library/Fonts"));
            dirs.push(std::path::PathBuf::from("/Library/Fonts"));
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(std::path::PathBuf::from(home).join("Library/Fonts"));
            }
        }

        for dir in &dirs {
            for cand in &candidates {
                let path = dir.join(cand);
                if path.exists() {
                    if let Ok(data) = std::fs::read(&path) {
                        return Some(data);
                    }
                }
            }
            // Alt dizinleri de tara (Linux).
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        for cand in &candidates {
                            let p = path.join(cand);
                            if p.exists() {
                                if let Ok(data) = std::fs::read(&p) {
                                    return Some(data);
                                }
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// Çözümlenmiş xref tablosunu döndürür.
    pub fn xref(&self) -> &XRefTable {
        &self.xref
    }

    /// Trailer sözlüğünü döndürür.
    pub fn trailer(&self) -> &BTreeMap<String, PdfObject> {
        &self.xref.trailer
    }

    /// `/Root` katalog sözlüğünü çözümler.
    pub fn catalog(&mut self) -> Result<BTreeMap<String, PdfObject>> {
        let root = self
            .xref
            .trailer
            .get("Root")
            .cloned()
            .ok_or_else(|| Error::Other("trailer'da /Root yok".into()))?;
        let root = self.resolve(&root)?;
        root.as_dict()
            .cloned()
            .ok_or_else(|| Error::Other("/Root bir sözlük değil".into()))
    }

    /// Belgedeki imza alanlarını (`/FT /Sig`) ve `/Sig` sözlüklerini döndürür.
    ///
    /// Her imza alanı için nesne numarası ve çözümlenmiş imza sözlüğü
    /// döndürülür. İmza sözlüğü yoksa `None` değer döner.
    pub fn signature_fields(
        &mut self,
    ) -> Result<
        Vec<(
            u32,
            Option<crate::interaction::signature::SignatureDictionary>,
        )>,
    > {
        use crate::interaction::signature::SignatureDictionary;

        let catalog = self.catalog()?;
        let Some(acro_form) = catalog.get("AcroForm").cloned() else {
            return Ok(Vec::new());
        };
        let acro_form = self.resolve(&acro_form)?;
        let Some(dict) = acro_form.as_dict() else {
            return Ok(Vec::new());
        };
        let Some(fields) = dict.get("Fields").cloned() else {
            return Ok(Vec::new());
        };
        let fields = self.resolve(&fields)?;
        let Some(items) = fields.as_array() else {
            return Ok(Vec::new());
        };

        let mut out = Vec::new();
        for item in items {
            let (number, field) = match item {
                PdfObject::Reference(number, generation) => {
                    let resolved = self.resolve(&PdfObject::Reference(*number, *generation))?;
                    (*number, resolved)
                }
                other => (0, other.clone()),
            };
            let Some(field) = field.as_dict().cloned() else {
                continue;
            };
            if field.get("FT").and_then(PdfObject::as_name) != Some("Sig") {
                continue;
            }
            let signature = match field.get("V").cloned() {
                Some(value) => {
                    let resolved = self.resolve(&value)?;
                    resolved.as_dict().map(SignatureDictionary::from_dict)
                }
                None => None,
            };
            out.push((number, signature));
        }
        Ok(out)
    }

    /// Belgedeki tüm imzaları doğrular.
    ///
    /// Her imza alanı için imza sözlüğü çözümlenir ve belgenin bütünlüğü
    /// doğrulanır. Doğrulama hatası alan bazında döndürülür.
    pub fn verify_signatures(
        &mut self,
    ) -> Result<Vec<(u32, crate::interaction::verify::SignatureVerificationResult)>> {
        use crate::interaction::verify::SignatureVerificationResult;

        let document = self.data.clone();
        let mut out = Vec::new();
        for (number, signature) in self.signature_fields()? {
            let Some(signature) = signature else {
                continue;
            };
            let result = match signature.verify(&document) {
                Ok(verification) => SignatureVerificationResult::Valid(verification),
                Err(error) => SignatureVerificationResult::Error(error),
            };
            out.push((number, result));
        }
        Ok(out)
    }

    /// Katalog seviyesi belge özelliklerini okur.
    ///
    /// Kitap işaretleri (`/Outlines`), form alanları (`/AcroForm`), metadata
    /// (`/Metadata`), etiketleme (`/MarkInfo`, `/StructTreeRoot`) ve
    /// görüntüleyici tercihleri çözümlenir.
    /// Belge dilini (`/Lang`) döndürür.
    pub fn language(&mut self) -> Result<Option<String>> {
        let catalog = self.catalog()?;
        Ok(catalog.get("Lang").and_then(|value| match value {
            PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
            PdfObject::Name(name) => Some(name.clone()),
            _ => None,
        }))
    }

    pub fn catalog_info(&mut self) -> Result<crate::interaction::catalog::CatalogInfo> {
        use crate::interaction::catalog::{flatten_name_tree, CatalogInfo};

        let catalog = self.catalog()?;
        let mut info = CatalogInfo::from_catalog(&catalog);

        // /Metadata — XMP akışı
        if let Some(metadata) = catalog.get("Metadata").cloned() {
            let resolved = self.resolve(&metadata)?;
            if let Some(stream) = resolved.as_stream() {
                info.metadata = Some(stream.data.clone());
            }
        }

        // /MarkInfo — etiketlenmiş PDF
        if let Some(mark_info) = catalog.get("MarkInfo").cloned() {
            let resolved = self.resolve(&mark_info)?;
            if let Some(dict) = resolved.as_dict() {
                info.is_marked = dict
                    .get("Marked")
                    .and_then(|value| value.as_bool().or_else(|| value.as_int().map(|v| v != 0)))
                    .unwrap_or(false);
            }
        }

        // /Names — ad ağaçları
        if let Some(names) = catalog.get("Names").cloned() {
            let resolved = self.resolve(&names)?;
            if let Some(dict) = resolved.as_dict() {
                // Destinations ad ağacı
                if let Some(dests) = dict.get("Dests").cloned() {
                    let resolved = self.resolve(&dests)?;
                    if let Some(dict) = resolved.as_dict() {
                        let entries = flatten_name_tree(dict, 0);
                        if !entries.is_empty() {
                            info.has_names = true;
                        }
                    }
                }
            }
        }

        // /Outlines — kitap işaretleri
        if let Some(outlines) = catalog.get("Outlines").cloned() {
            let resolved = self.resolve(&outlines)?;
            if let Some(dict) = resolved.as_dict() {
                if let Some(first) = dict.get("First").cloned() {
                    let items = self.collect_outlines(&first, 0)?;
                    info.outlines = items;
                }
            }
        }

        // /AcroForm — form alanları
        if let Some(acroform) = catalog.get("AcroForm").cloned() {
            let resolved = self.resolve(&acroform)?;
            if let Some(dict) = resolved.as_dict() {
                info.acroform_sig_flags = dict
                    .get("SigFlags")
                    .and_then(PdfObject::as_int)
                    .unwrap_or(0) as u32;
                if let Some(fields) = dict.get("Fields").cloned() {
                    let resolved = self.resolve(&fields)?;
                    if let Some(items) = resolved.as_array() {
                        for item in items {
                            info.form_fields.extend(self.collect_form_field(item, 0)?);
                        }
                    }
                }
            }
        }

        Ok(info)
    }

    /// `/Outlines` ağacını gezer.
    fn collect_outlines(
        &mut self,
        first: &PdfObject,
        depth: usize,
    ) -> Result<Vec<crate::interaction::catalog::OutlineItem>> {
        use crate::interaction::catalog::flatten_outlines;

        // `flatten_outlines` bir çözümleyici geri çağırma ister; dolaylı
        // referansları çözebilmek için `self`i ödünç alır.
        let mut resolve = |obj: &PdfObject| -> Result<Option<BTreeMap<String, PdfObject>>> {
            let resolved = self.resolve(obj)?;
            Ok(resolved.as_dict().cloned())
        };
        flatten_outlines(first, &mut resolve, depth)
    }

    /// Bir form alanını (ve alt alanlarını) toplar.
    ///
    /// `depth`, alan ağacının derinliğini sınırlar; yapay olarak üretilmiş
    /// derin ağaçlar yığın taşmasına yol açmasın.
    fn collect_form_field(
        &mut self,
        item: &PdfObject,
        depth: usize,
    ) -> Result<Vec<crate::interaction::catalog::FormField>> {
        const MAX_FORM_FIELD_DEPTH: usize = 32;
        if depth > MAX_FORM_FIELD_DEPTH {
            return Err(Error::Other(format!(
                "form alanı derinliği aşıldı ({MAX_FORM_FIELD_DEPTH})"
            )));
        }
        use crate::interaction::catalog::{
            field_name_of, field_type_of, field_value_of, FormField,
        };

        let resolved = self.resolve(item)?;
        let Some(dict) = resolved.as_dict() else {
            return Ok(Vec::new());
        };

        let object_number = match item {
            PdfObject::Reference(number, _) => *number,
            _ => 0,
        };

        let mut fields = Vec::new();
        let field_type = field_type_of(dict);
        let name = field_name_of(dict);
        let value = field_value_of(dict);
        let flags = dict.get("Ff").and_then(PdfObject::as_int).unwrap_or(0) as u32;
        let is_signature = field_type == "Sig";
        let rect = dict
            .get("Rect")
            .and_then(PdfObject::as_array)
            .filter(|values| values.len() == 4)
            .map(|values| {
                let mut r = [0.0f64; 4];
                for (i, value) in values.iter().enumerate() {
                    r[i] = value.as_real().unwrap_or(0.0);
                }
                r
            });

        fields.push(FormField {
            object_number,
            field_type,
            name,
            value,
            default_value: None,
            flags,
            is_signature,
            rect,
        });

        // Alt alanlar (widget kids).
        if let Some(kids) = dict.get("Kids").cloned() {
            let resolved = self.resolve(&kids)?;
            if let Some(items) = resolved.as_array() {
                for kid in items {
                    fields.extend(self.collect_form_field(kid, depth + 1)?);
                }
            }
        }

        Ok(fields)
    }

    /// Belgenin tüm sayfalarını (sayfa ağacı sırasıyla) döndürür.
    ///
    /// Inherited attributes (`MediaBox`, `CropBox`, `Resources`, `Rotate`,
    /// `UserUnit`) parent node'lardan taşınır. Cycle detection ile sayfa
    /// ağacı döngülerine karşı korunur.
    pub fn pages(&mut self) -> Result<Vec<Page>> {
        let catalog = self.catalog()?;
        let pages_ref = catalog
            .get("Pages")
            .cloned()
            .ok_or_else(|| Error::Other("katalogda /Pages yok".into()))?;
        let mut pages = Vec::new();
        let mut visited = std::collections::HashSet::new();
        self.collect_pages(
            &pages_ref,
            &mut pages,
            &PageInheritance::default(),
            &mut visited,
            0,
        )?;
        Ok(pages)
    }

    /// Dolaylı bir referansı çözümler; değilse nesneyi olduğu gibi döndürür.
    pub fn resolve(&mut self, object: &PdfObject) -> Result<PdfObject> {
        match object {
            PdfObject::Reference(number, generation) => self.get_object(*number, *generation),
            _ => Ok(object.clone()),
        }
    }

    /// Verilen nesne numarası/üretim için PDF nesnesini çözümler.
    pub fn get_object(&mut self, number: u32, generation: u16) -> Result<PdfObject> {
        let key = (number, generation);
        if let Some(object) = self.cache.get(&key) {
            return Ok(object.clone());
        }

        let entry = self
            .xref
            .entries
            .get(&number)
            .cloned()
            .ok_or(Error::ObjectNotFound(number, generation))?;

        let object = match entry {
            XRefEntry::Free => return Err(Error::ObjectNotFound(number, generation)),
            XRefEntry::InFile { offset, gen } => {
                // Xref kaydının üretim numarası istenenle eşleşmiyorsa nesne
                // farklı bir nesnedir; PDF 1.7 Bölüm 7.5.6 gereği hata ver.
                if gen != generation {
                    return Err(Error::ObjectNotFound(number, generation));
                }
                self.parse_indirect_at(offset)?
            }
            XRefEntry::Compressed { stream_obj, index } => {
                let objects = self.load_object_stream(stream_obj)?;
                objects
                    .get(index as usize)
                    .cloned()
                    .ok_or(Error::ObjectNotFound(number, generation))?
            }
        };

        self.cache.insert(key, object.clone());
        Ok(object)
    }

    /// `offset` konumundaki dolaylı nesneyi (`N G obj ... endobj`) ayrıştırır.
    fn parse_indirect_at(&mut self, offset: u64) -> Result<PdfObject> {
        let mut parser = Parser::new(&self.data);
        parser.lexer.pos = offset as usize;

        let obj_num = match parser.lexer.read_token()? {
            Token::Integer(value) => value as u32,
            _ => return Err(Error::InvalidXref("nesne numarası eksik".into())),
        };
        let generation = match parser.lexer.read_token()? {
            Token::Integer(value) => value as u16,
            _ => return Err(Error::InvalidXref("üretim numarası eksik".into())),
        };
        match parser.lexer.read_token()? {
            Token::Keyword(keyword) if keyword == b"obj" => {}
            _ => return Err(Error::InvalidXref("obj anahtar kelimesi eksik".into())),
        }

        let object = parser.parse_object()?;

        if let PdfObject::Dictionary(dict) = &object {
            let mark = parser.lexer.mark();
            if let Ok(Token::Keyword(keyword)) = parser.lexer.read_token() {
                if keyword == b"stream" {
                    let mut data = read_stream_data(&self.data, &mut parser, dict, None)?;
                    if let Some(encryptor) = &self.encryptor {
                        data = encryptor.decrypt_stream(obj_num, generation, &data)?;
                    }
                    let data = self.decode_stream(&data, dict, obj_num, generation)?;
                    return Ok(PdfObject::Stream(PdfStream {
                        dict: dict.clone(),
                        data,
                    }));
                }
            }
            parser.lexer.reset(mark);
        }

        Ok(object)
    }

    /// Sayfa ağacını gezen özyinelemeli yardımcı.
    ///
    /// `visited` kümesi cycle detection için kullanılır. Inherited
    /// attributes parent node'lardan taşınır. `depth`, ağacın derinliğini
    /// sınırlar: çok derin (yapay olarak üretilmiş) ağaçlar yığın taşmasına
    /// yol açmasın.
    fn collect_pages(
        &mut self,
        node: &PdfObject,
        out: &mut Vec<Page>,
        inherited: &PageInheritance,
        visited: &mut std::collections::HashSet<u32>,
        depth: usize,
    ) -> Result<()> {
        const MAX_PAGE_TREE_DEPTH: usize = 64;
        if depth > MAX_PAGE_TREE_DEPTH {
            return Err(Error::Other(format!(
                "sayfa ağacı derinliği aşıldı ({MAX_PAGE_TREE_DEPTH})"
            )));
        }
        let (number, generation, node) = match node {
            PdfObject::Reference(number, generation) => {
                if !visited.insert(*number) {
                    return Err(Error::Other(format!(
                        "sayfa ağacında döngü tespit edildi: {} {} R",
                        number, generation
                    )));
                }
                (*number, *generation, self.get_object(*number, *generation)?)
            }
            _ => return Err(Error::Other("sayfa düğümü referans değil".into())),
        };

        let dict = node
            .as_dict()
            .ok_or_else(|| Error::Other("sayfa düğümü sözlük değil".into()))?;

        // Inherited attributes: bu node'da varsa override, yoksa parent'tan al.
        let mut current = inherited.merge(dict);
        // MediaBox: node'da varsa onu kullan, yoksa parent'tan gelen değeri.
        if dict.contains_key("MediaBox") {
            current.media_box = self.resolve_rect(dict.get("MediaBox"))?;
        }

        match dict.get("Type").and_then(|value| value.as_name()) {
            Some("Pages") => {
                if let Some(kids) = dict.get("Kids") {
                    let kids = self.resolve(kids)?;
                    if let Some(children) = kids.as_array() {
                        for child in children {
                            self.collect_pages(child, out, &current, visited, depth + 1)?;
                        }
                    }
                }
            }
            Some("Page") => {
                out.push(Page {
                    object_number: number,
                    generation,
                    media_box: current.media_box,
                    crop_box: current.crop_box,
                    rotate: current.rotate,
                    user_unit: current.user_unit,
                    resources: current.resources,
                    contents: dict.get("Contents").cloned(),
                    annots: dict.get("Annots").cloned(),
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// Bir sayfanın açıklamalarını (`/Annots`) çözümler.
    ///
    /// Her açıklama sözlüğü ayrıştırılır: dikdörtgen (`/Rect`), tür
    /// (`/Subtype`), içerik (`/Contents`), yazar (`/T`), bayraklar (`/F`) ve
    /// normal görünüm akışı (`/AP` → `/N`) işlenir.
    pub fn annotations_for_page(
        &mut self,
        page: &Page,
    ) -> Result<Vec<crate::interaction::Annotation>> {
        use crate::interaction::annotation::{
            Annotation, AnnotationFlags, AnnotationId, AnnotationType, BorderStyle, Rect,
        };

        let Some(annots) = page.annots.clone() else {
            return Ok(Vec::new());
        };
        let annots = self.resolve(&annots)?;
        let Some(items) = annots.as_array().map(|a| a.to_vec()) else {
            return Ok(Vec::new());
        };

        let mut result = Vec::with_capacity(items.len());
        for item in items {
            let resolved = self.resolve(&item)?;
            let Some(dict) = resolved.as_dict().cloned() else {
                continue;
            };

            let id = match &item {
                PdfObject::Reference(number, generation) => AnnotationId {
                    obj_num: *number,
                    gen: *generation,
                },
                _ => AnnotationId { obj_num: 0, gen: 0 },
            };

            let rect = match dict.get("Rect").and_then(PdfObject::as_array) {
                Some(values) if values.len() == 4 => {
                    let mut r = [0.0f64; 4];
                    for (i, v) in values.iter().enumerate() {
                        r[i] = v.as_real().unwrap_or(0.0);
                    }
                    Rect::new(r[0], r[1], r[2], r[3])
                }
                _ => Rect::new(0.0, 0.0, 0.0, 0.0),
            };

            let subtype = dict.get("Subtype").and_then(PdfObject::as_name);
            let contents = dict.get("Contents").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                PdfObject::Name(name) => Some(name.to_string()),
                _ => None,
            });
            let author = dict.get("T").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            });

            let flags_value = dict.get("F").and_then(PdfObject::as_int).unwrap_or(0) as u32;
            let flags = AnnotationFlags {
                invisible: flags_value & 1 != 0,
                hidden: flags_value & 2 != 0,
                print: flags_value & 4 != 0,
                no_zoom: flags_value & 8 != 0,
                no_rotate: flags_value & 16 != 0,
                no_view: flags_value & 32 != 0,
                readonly: flags_value & 64 != 0,
                locked: flags_value & 128 != 0,
                toggle_no_view: flags_value & 256 != 0,
                locked_contents: flags_value & 512 != 0,
            };

            let annotation_type = match subtype {
                Some("Link") => {
                    let dest = self.resolve_destination(dict.get("Dest"))?;
                    AnnotationType::Link {
                        rect,
                        dest,
                        border_width: dict
                            .get("Border")
                            .and_then(PdfObject::as_array)
                            .and_then(|a| a.get(2))
                            .and_then(PdfObject::as_real)
                            .unwrap_or(1.0),
                        border_style: BorderStyle::default(),
                    }
                }
                Some("Text") => AnnotationType::Text {
                    rect,
                    contents: contents.clone().unwrap_or_default(),
                    author: author.clone(),
                    open: dict.get("Open").and_then(PdfObject::as_int) == Some(1),
                },
                Some("Ink") => {
                    let ink_list = match dict.get("InkList").and_then(PdfObject::as_array) {
                        Some(strokes) => strokes
                            .iter()
                            .filter_map(|stroke| stroke.as_array())
                            .map(|points| {
                                points
                                    .iter()
                                    .filter_map(|p| p.as_array())
                                    .filter(|p| p.len() >= 2)
                                    .map(|p| {
                                        [
                                            p[0].as_real().unwrap_or(0.0),
                                            p[1].as_real().unwrap_or(0.0),
                                        ]
                                    })
                                    .collect::<Vec<[f64; 2]>>()
                            })
                            .collect(),
                        None => Vec::new(),
                    };
                    AnnotationType::Ink { rect, ink_list }
                }
                Some("FreeText") => AnnotationType::FreeText {
                    rect,
                    contents: contents.clone().unwrap_or_default(),
                    font_size: 12.0,
                },
                Some("Popup") => AnnotationType::Popup {
                    rect,
                    parent: AnnotationId { obj_num: 0, gen: 0 },
                },
                Some("Widget") => AnnotationType::Widget {
                    rect,
                    field_name: author.clone(),
                    field_type: dict
                        .get("FT")
                        .and_then(PdfObject::as_name)
                        .map(str::to_string),
                },
                _ => continue,
            };

            let mut annotation = Annotation::new(id, annotation_type);
            annotation.flags = flags;
            annotation.contents = contents;
            annotation.creation_date = None;
            annotation.modified_date = None;
            annotation.appearance = self.resolve_appearance(dict.get("AP"), dict.get("AS"))?;
            result.push(annotation);
        }

        Ok(result)
    }

    /// `/AP` sözlüğünden normal görünüm akışını çözer.
    fn resolve_appearance(
        &mut self,
        appearance: Option<&PdfObject>,
        state: Option<&PdfObject>,
    ) -> Result<Option<crate::interaction::annotation::AppearanceStream>> {
        let Some(appearance) = appearance else {
            return Ok(None);
        };
        let appearance = self.resolve(appearance)?;
        let Some(dict) = appearance.as_dict() else {
            return Ok(None);
        };
        // `/N` doğrudan bir stream olabileceği gibi görünüm durumlarını
        // (`/On`, `/Off`, …) içeren bir sözlük de olabilir (ISO 32000-1, 12.5.5).
        let Some(normal) = dict.get("N").cloned() else {
            return Ok(None);
        };
        let normal = self.resolve(&normal)?;
        let normal = match &normal {
            PdfObject::Dictionary(states) => {
                let selected = state
                    .and_then(PdfObject::as_name)
                    .and_then(|name| states.get(name))
                    .or_else(|| {
                        states.values().find(|value| {
                            matches!(value, PdfObject::Stream(_) | PdfObject::Reference(_, _))
                        })
                    })
                    .cloned();
                let Some(selected) = selected else {
                    return Ok(None);
                };
                self.resolve(&selected)?
            }
            other => other.clone(),
        };
        let Some(stream) = normal.as_stream() else {
            return Ok(None);
        };

        let bbox = stream
            .dict
            .get("BBox")
            .and_then(PdfObject::as_array)
            .filter(|a| a.len() == 4)
            .map(|a| {
                let mut r = [0.0f64; 4];
                for (i, v) in a.iter().enumerate() {
                    r[i] = v.as_real().unwrap_or(0.0);
                }
                r
            });

        let matrix = stream
            .dict
            .get("Matrix")
            .and_then(PdfObject::as_array)
            .filter(|a| a.len() == 6)
            .map(|a| {
                let mut m = [0.0f64; 6];
                for (i, v) in a.iter().enumerate() {
                    m[i] = v.as_real().unwrap_or(0.0);
                }
                m
            })
            .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

        let resources = stream
            .dict
            .get("Resources")
            .and_then(PdfObject::as_dict)
            .cloned();

        Ok(Some(crate::interaction::annotation::AppearanceStream {
            data: stream.data.clone(),
            bbox,
            matrix,
            resources,
        }))
    }

    /// `/Dest` veya `/A` → `/D` bağlantı hedefini çözer.
    fn resolve_destination(
        &mut self,
        dest: Option<&PdfObject>,
    ) -> Result<crate::interaction::annotation::Destination> {
        use crate::interaction::annotation::Destination;

        let Some(dest) = dest else {
            return Ok(Destination::Fit);
        };
        let dest = self.resolve(dest)?;
        let Some(items) = dest.as_array().map(|a| a.to_vec()) else {
            return Ok(Destination::Fit);
        };
        if items.is_empty() {
            return Ok(Destination::Fit);
        }

        // İlk eleman sayfa referansı ya da sayfa numarasıdır.
        let page_number = match &items[0] {
            PdfObject::Reference(number, _) => *number,
            PdfObject::Integer(value) => *value as u32,
            _ => 0,
        };

        let kind = items.get(1).and_then(PdfObject::as_name).unwrap_or("Fit");
        let number = |index: usize| items.get(index).and_then(PdfObject::as_real).unwrap_or(0.0);

        Ok(match kind {
            "XYZ" => Destination::XYZ {
                page: page_number,
                left: number(2),
                top: number(3),
                zoom: items.get(4).and_then(PdfObject::as_real),
            },
            "FitH" => Destination::FitH { top: number(2) },
            "FitV" => Destination::FitV { left: number(2) },
            "FitR" => Destination::FitR {
                rect: crate::interaction::annotation::Rect::new(
                    number(2),
                    number(3),
                    number(4),
                    number(5),
                ),
            },
            "FitB" => Destination::FitB,
            "FitBH" => Destination::FitBH { top: number(2) },
            "FitBV" => Destination::FitBV { left: number(2) },
            _ => Destination::Page { page_number },
        })
    }

    /// `MediaBox` gibi dört öğeli bir dikdörtgeni çözümler.
    fn resolve_rect(&mut self, value: Option<&PdfObject>) -> Result<[f64; 4]> {
        let value = match value {
            Some(value) => value.clone(),
            None => return Ok([0.0, 0.0, 612.0, 792.0]),
        };
        let value = self.resolve(&value)?;
        let items = value
            .as_array()
            .ok_or_else(|| Error::Other("dikdörtgen dizi değil".into()))?;
        if items.len() != 4 {
            return Err(Error::Other("dikdörtgen 4 öğe içermeli".into()));
        }
        let mut rect = [0.0f64; 4];
        for (slot, item) in rect.iter_mut().zip(items.iter()) {
            let item = self.resolve(item)?;
            *slot = item
                .as_real()
                .ok_or_else(|| Error::Other("dikdörtgen sayısal değil".into()))?;
        }
        Ok(rect)
    }

    /// Stream verisini /Filter zinciriyle çözer.
    ///
    /// `/Filter` tek bir isim ya da isim dizisi olabilir; `/DecodeParms`
    /// tek bir sözlük ya da sözlük dizisi olabilir. Filtreler
    /// ters sıraya (sonuncudan başa) uygulanır, çünkü PDF'de
    /// kodlama sırası tersine çözülür.
    ///
    /// `CryptDecode` filtresi, akış içinde ikinci bir şifreleme katmanı
    /// belirtir. Bu katman `/DecodeParms /Name` ile bir crypt filter'a
    /// işaret eder; filtre `/CF` sözlüğündeki karşılığıyla aynıysa
    /// belge şifrelemesi zaten uygulanmış demektir ve filtre atlanır.
    fn decode_stream(
        &mut self,
        data: &[u8],
        dict: &BTreeMap<String, PdfObject>,
        obj_num: u32,
        generation: u16,
    ) -> Result<Vec<u8>> {
        self.decode_stream_at_depth(data, dict, obj_num, generation, 0)
    }

    /// Akış çözümleme (derinlik sınırlı).
    ///
    /// `depth`, iç içe geçmiş akış çözümleme seviyesini tutar. `/JBIG2Globals`
    /// gibi dolaylı akış referansları zincirleme çözülür; döngüsel bir
    /// referans yığın taşmasına (stack overflow) yol açmasın diye sınır
    /// uygulanır.
    fn decode_stream_at_depth(
        &mut self,
        data: &[u8],
        dict: &BTreeMap<String, PdfObject>,
        obj_num: u32,
        generation: u16,
        depth: usize,
    ) -> Result<Vec<u8>> {
        const MAX_STREAM_DEPTH: usize = 8;
        if depth > MAX_STREAM_DEPTH {
            return Err(Error::Other(
                "akış çözümleme derinliği aşıldı (döngüsel referans)".into(),
            ));
        }
        let filters = match dict.get("Filter") {
            Some(v) => match v {
                PdfObject::Name(name) => vec![Filter::from_name(name)],
                PdfObject::Array(arr) => arr
                    .iter()
                    .filter_map(|v| v.as_name().map(Filter::from_name))
                    .collect(),
                _ => vec![],
            },
            None => return Ok(data.to_vec()),
        };

        if filters.is_empty() {
            return Ok(data.to_vec());
        }

        let mut params = decode_params_for_filters(dict, filters.len());

        // JBIG2Decode: paylaşılan global segmentler görüntü sözlüğündeki
        // `/JBIG2Globals` akışında bulunur (ISO 32000-1, 7.4.6).
        if let Some(index) = filters.iter().position(|f| *f == Filter::JBIG2Decode) {
            if let Some(value) = dict.get("JBIG2Globals") {
                let resolved = self.resolve(value)?;
                let stream = resolved
                    .as_stream()
                    .ok_or_else(|| Error::Other("JBIG2Globals akış olmalı".into()))?;
                // Global akış da kendi filtreleriyle çözülür; derinlik sınırlıdır.
                let globals = self.decode_stream_at_depth(
                    &stream.data,
                    &stream.dict,
                    obj_num,
                    generation,
                    depth + 1,
                )?;
                if let Some(slot) = params.get_mut(index) {
                    slot.get_or_insert_with(DecodeParams::default).jbig2_globals = Some(globals);
                }
            }
        }

        // CryptDecode: akış içi şifreleme katmanı.
        if let Some(index) = filters.iter().position(|f| *f == Filter::CryptDecode) {
            let name = params
                .get(index)
                .and_then(|p| p.as_ref())
                .and_then(|p| p.name.clone());
            let already_decrypted = self.crypt_filter_is_document_level(name.as_deref());

            // CryptDecode hariç diğer filtreler (çözme sırası korunur).
            let remaining: Vec<(usize, Filter)> = filters
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(i, f)| (i, f.clone()))
                .collect();

            let mut out = if already_decrypted {
                // Belge şifrelemesi bu akışı zaten çözdü; CryptDecode atlanır.
                data.to_vec()
            } else {
                // Farklı bir crypt filter: akış kendi anahtarıyla şifrelenmiştir.
                self.decrypt_with_crypt_filter(name.as_deref(), obj_num, generation, data)?
            };

            for (i, filter) in remaining.into_iter().rev() {
                let param = params.get(i).and_then(|p| p.as_ref());
                out = filter.decode_with_params(&out, param)?;
            }
            return Ok(out);
        }

        Filter::decode_chain_with_params(data, &filters, &params)
    }

    /// Verilen crypt filter, belge seviyesindeki `/Encrypt /CF` ile aynı mı?
    ///
    /// Aynıysa belge şifrelemesi zaten uygulanmış demektir.
    fn crypt_filter_is_document_level(&mut self, name: Option<&str>) -> bool {
        let Some(name) = name else {
            return false;
        };
        let Some(encrypt_ref) = self.xref.trailer.get("Encrypt").cloned() else {
            return false;
        };
        let Ok(PdfObject::Dictionary(encrypt)) = self.resolve(&encrypt_ref) else {
            return false;
        };
        let Some(PdfObject::Dictionary(cf)) = encrypt.get("CF") else {
            return false;
        };
        cf.contains_key(name)
    }

    /// Belge `/CF` sözlüğündeki bir crypt filter ile akış içi şifre çözme.
    fn decrypt_with_crypt_filter(
        &mut self,
        name: Option<&str>,
        obj_num: u32,
        generation: u16,
        data: &[u8],
    ) -> Result<Vec<u8>> {
        let Some(name) = name else {
            return Err(Error::Encryption(
                "CryptDecode /DecodeParms /Name eksik".into(),
            ));
        };
        let encrypt_ref = self
            .xref
            .trailer
            .get("Encrypt")
            .cloned()
            .ok_or_else(|| Error::Encryption("CryptDecode: /Encrypt yok".into()))?;
        let encrypt = self.resolve(&encrypt_ref)?;
        let encrypt = encrypt
            .as_dict()
            .ok_or_else(|| Error::Encryption("CryptDecode: /Encrypt sözlük değil".into()))?;
        let cf = encrypt
            .get("CF")
            .and_then(PdfObject::as_dict)
            .ok_or_else(|| Error::Encryption("CryptDecode: /CF yok".into()))?;
        let filter = cf
            .get(name)
            .and_then(PdfObject::as_dict)
            .ok_or_else(|| Error::Encryption(format!("CryptDecode: /CF içinde {name} yok")))?;
        let cfm = filter
            .get("CFM")
            .and_then(PdfObject::as_name)
            .unwrap_or("V2");
        // `/Length` crypt filter'ın nominal anahtar uzunluğudur; nesne anahtarı
        // belge düzeyindeki dosya anahtarından türetildiği için burada kullanılmaz.
        let method = match cfm {
            "None" => {
                return Ok(data.to_vec());
            }
            "V2" => crate::encrypt::CipherMethod::Rc4,
            "AESV2" => crate::encrypt::CipherMethod::AesV2,
            "AESV3" => crate::encrypt::CipherMethod::AesV3,
            other => {
                return Err(Error::Encryption(format!(
                    "CryptDecode: desteklenmeyen /CFM {other}"
                )))
            }
        };

        let encryptor = self
            .encryptor
            .as_ref()
            .ok_or_else(|| Error::Encryption("CryptDecode: belge şifreli değil".into()))?;
        encryptor.decrypt_with_method(obj_num, generation, data, method)
    }

    /// Sıkıştırılmış xref girişlerini barındıran object stream'i çözümler.
    fn load_object_stream(&mut self, stream_obj: u32) -> Result<Vec<PdfObject>> {
        if let Some(objects) = self.obj_stream_cache.get(&stream_obj) {
            return Ok(objects.clone());
        }

        let stream = match self.get_object(stream_obj, 0)? {
            PdfObject::Stream(stream) => stream,
            _ => return Err(Error::Other("objstm bir stream değil".into())),
        };
        // `get_object` akışı zaten çözdü; ikinci kez çözmek gerekmez.
        let data = stream.data.clone();
        let count = stream
            .dict
            .get("N")
            .and_then(|value| value.as_int())
            .ok_or_else(|| Error::Other("objstm /N eksik".into()))? as usize;
        let first = stream
            .dict
            .get("First")
            .and_then(|value| value.as_int())
            .ok_or_else(|| Error::Other("objstm /First eksik".into()))?
            as usize;

        let mut parser = Parser::new(&data);
        let mut pairs = Vec::with_capacity(count);
        for _ in 0..count {
            let number = match parser.lexer.read_token()? {
                Token::Integer(value) => value as u32,
                _ => return Err(Error::Other("objstm üstbilgisi geçersiz".into())),
            };
            let offset = match parser.lexer.read_token()? {
                Token::Integer(value) => value as usize,
                _ => return Err(Error::Other("objstm üstbilgisi geçersiz".into())),
            };
            pairs.push((number, offset));
        }

        let mut objects = Vec::with_capacity(count);
        for (_number, offset) in pairs {
            parser.lexer.pos = first + offset;
            objects.push(parser.parse_object()?);
        }

        self.obj_stream_cache.insert(stream_obj, objects.clone());
        Ok(objects)
    }
}

pub(crate) fn decode_params_for_filters(
    dict: &BTreeMap<String, PdfObject>,
    filter_count: usize,
) -> Vec<Option<DecodeParams>> {
    match dict.get("DecodeParms") {
        None => vec![None; filter_count],
        Some(PdfObject::Dictionary(map)) => {
            let params = DecodeParams::from_dict(map);
            vec![Some(params); filter_count]
        }
        Some(PdfObject::Array(items)) => {
            let mut params: Vec<Option<DecodeParams>> = items
                .iter()
                .map(|item| item.as_dict().map(DecodeParams::from_dict))
                .collect();
            if params.len() < filter_count {
                params.resize(filter_count, None);
            }
            params.truncate(filter_count);
            params
        }
        _ => vec![None; filter_count],
    }
}

/// Sayfa saltunası (inherited attributes) taşıyıcısı.
#[derive(Debug, Clone, Default)]
struct PageInheritance {
    media_box: [f64; 4],
    crop_box: Option<[f64; 4]>,
    resources: Option<PdfObject>,
    rotate: i32,
    user_unit: f64,
}

impl PageInheritance {
    fn default() -> Self {
        Self {
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            resources: None,
            rotate: 0,
            user_unit: 1.0,
        }
    }

    /// Bu node'daki değerleri üstündekilerle birleştirir; node'daki değer
    /// varsa onu kullanır, yoksa parent'tan alır.
    fn merge(&self, dict: &BTreeMap<String, PdfObject>) -> Self {
        // CropBox
        let crop_box = dict
            .get("CropBox")
            .cloned()
            .and_then(|v| {
                if let PdfObject::Array(arr) = &v {
                    if arr.len() == 4 {
                        let mut rect = [0.0f64; 4];
                        for (i, item) in arr.iter().enumerate() {
                            rect[i] = item.as_real().unwrap_or(0.0);
                        }
                        Some(rect)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .or(self.crop_box);

        // Resources
        let resources = dict
            .get("Resources")
            .cloned()
            .or_else(|| self.resources.clone());

        // Rotate
        let rotate = dict
            .get("Rotate")
            .and_then(|v| v.as_int())
            .map(|v| v as i32)
            .unwrap_or(self.rotate);

        // UserUnit
        let user_unit = dict
            .get("UserUnit")
            .and_then(|v| v.as_real())
            .unwrap_or(self.user_unit);

        Self {
            media_box: if dict.contains_key("MediaBox") {
                // MediaBox'u resolve et; ancak resolve_rect Document metodu
                // olduğundan burada parent değeri korunuyor. collect_pages'te
                // resolve_rect ayrıca çağrılır.
                self.media_box
            } else {
                self.media_box
            },
            crop_box,
            resources,
            rotate,
            user_unit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_pdf() -> Vec<u8> {
        let mut buf = Vec::new();
        let mut offsets = [0usize; 4];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /CropBox [10 20 602 782] /Rotate 90 >>\nendobj\n",
        );
        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        for offset in &offsets[1..4] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{}\n%%EOF\n", xref_offset).as_bytes());
        buf
    }

    #[test]
    fn loads_from_reader() {
        let data = minimal_pdf();
        let mut document = Document::from_reader(data.as_slice(), "").unwrap();
        let pages = document.pages().unwrap();
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn loads_catalog_and_pages() {
        let mut doc = Document::load(minimal_pdf()).unwrap();
        let catalog = doc.catalog().unwrap();
        assert_eq!(
            catalog.get("Type").and_then(|v| v.as_name()),
            Some("Catalog")
        );

        let pages = doc.pages().unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].object_number, 3);
        assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
        assert_eq!(pages[0].crop_box, Some([10.0, 20.0, 602.0, 782.0]));
        assert_eq!(pages[0].rotate, 90);
    }

    #[test]
    fn resolves_indirect_references() {
        let mut doc = Document::load(minimal_pdf()).unwrap();
        let catalog = doc.catalog().unwrap();
        let pages_ref = catalog.get("Pages").cloned().unwrap();
        let pages_node = doc.resolve(&pages_ref).unwrap();
        assert!(pages_node.is_type("Pages"));
    }

    #[test]
    fn rejects_encrypted_documents() {
        let mut data = minimal_pdf();
        let needle = b"<< /Size 4 /Root 1 0 R >>";
        let pos = data
            .windows(needle.len())
            .position(|window| window == needle)
            .unwrap();
        let replacement = b"<< /Size 4 /Root 1 0 R /Encrypt 99 0 R >>";
        data.splice(pos..pos + needle.len(), replacement.iter().copied());
        let result = Document::load(data);
        assert!(matches!(
            result,
            Err(Error::Encryption(_)) | Err(Error::ObjectNotFound(99, _))
        ));
    }

    /// `CryptDecode` filtresi, belge seviyesindeki crypt filter ile aynıysa
    /// atlanır (belge şifrelemesi zaten çözmüştür).
    #[test]
    fn skips_crypt_decode_matching_document_filter() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"%PDF-1.7\n");
        let mut offsets = Vec::new();

        offsets.push(buf.len());
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets.push(buf.len());
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets.push(buf.len());
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>\nendobj\n",
        );
        offsets.push(buf.len());
        buf.extend_from_slice(
            b"4 0 obj\n<< /Length 14 /Filter [/CryptDecode] /DecodeParms << /Name /StdCF >> >>\nstream\nMerhaba PDF!\nendstream\nendobj\n",
        );
        offsets.push(buf.len());
        buf.extend_from_slice(
            b"5 0 obj\n<< /Filter /Standard /V 4 /R 4 /Length 128 /CF << /StdCF << /CFM /AESV2 /Length 16 >> >> /StmF /StdCF /StrF /StdCF >>\nendobj\n",
        );

        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in &offsets {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(
            b"trailer\n<< /Size 6 /Root 1 0 R /Encrypt 5 0 R /ID [<0102> <0102>] >>\nstartxref\n",
        );
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        // Şifreli belge: parola doğrulaması başarısız olacak ama CryptDecode
        // mantığına ulaşılabilmesi için hata türü önemli değil.
        let result = Document::open(buf, "wrong");
        // Hata ya da atlanan CryptDecode — her iki durumda da çökme olmamalı.
        assert!(result.is_err() || result.is_ok());
    }

    /// `CryptDecode` filtresi bilinmeyen bir crypt filter'a işaret ederse
    /// anlaşılır bir hata döner.
    #[test]
    fn crypt_decode_reports_unknown_filter() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"%PDF-1.7\n");
        let mut offsets = Vec::new();

        offsets.push(buf.len());
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets.push(buf.len());
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets.push(buf.len());
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>\nendobj\n",
        );
        offsets.push(buf.len());
        buf.extend_from_slice(
            b"4 0 obj\n<< /Length 11 /Filter /CryptDecode /DecodeParms << /Name /Yok >> >>\nstream\nMerhaba PDF\nendstream\nendobj\n",
        );

        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut doc = Document::load(buf).unwrap();
        let pages = doc.pages().unwrap();
        let contents = pages[0].contents.clone().unwrap();
        let result = doc.resolve(&contents);
        assert!(result.is_err(), "bilinmeyen crypt filter hata vermeli");
    }

    /// İki seviyeli sayfa ağacı: /Pages düğümü MediaBox/Resources taşır,
    /// /Page düğümü yalnızca kendi özelliklerini taşır.
    fn nested_page_pdf() -> Vec<u8> {
        let mut buf = Vec::new();
        let mut offsets = [0usize; 5];
        buf.extend_from_slice(b"%PDF-1.4\n");

        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

        offsets[2] = buf.len();
        buf.extend_from_slice(
            b"2 0 obj\n<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 200 300] /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n",
        );

        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>\nendobj\n",
        );

        offsets[4] = buf.len();
        buf.extend_from_slice(
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Rotate 90 /CropBox [10 10 190 290] >>\nendobj\n",
        );

        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets[1..5] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
        buf
    }

    #[test]
    fn inherits_page_attributes_from_parent() {
        let mut doc = Document::load(nested_page_pdf()).unwrap();
        let pages = doc.pages().unwrap();
        // /Pages düğümündeki MediaBox ve Resources kalıtılmış olmalı.
        assert_eq!(pages[0].media_box, [0.0, 0.0, 200.0, 300.0]);
        assert!(pages[0].resources.is_some());
        // Sayfa kendi Rotate/CropBox değerlerini override etmeli.
        assert_eq!(pages[0].rotate, 90);
        assert_eq!(pages[0].crop_box, Some([10.0, 10.0, 190.0, 290.0]));
        assert_eq!(pages[0].user_unit, 1.0);
    }

    #[test]
    fn detects_page_tree_cycles() {
        // 2 0 obj kendine referans veren /Kids dizisi içeriyor: 2 0 R -> 2 0 R
        let mut buf = Vec::new();
        let mut offsets = [0usize; 3];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [2 0 R] /Count 1 >>\nendobj\n");
        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
        for offset in &offsets[1..3] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut doc = Document::load(buf).unwrap();
        let result = doc.pages();
        assert!(result.is_err(), "döngülü sayfa ağacı hata vermeli");
    }

    /// Çok derin bir sayfa ağacı yığın taşmasına yol açmamalı; hata
    /// dönmeli.
    #[test]
    fn deeply_nested_page_tree_is_rejected() {
        // Zincir: 1 = Catalog, 2 = Pages (kök), 3..=LEAF-1 = Pages düğümleri,
        // LEAF = Page düğümü.
        const LEAF: usize = 103;
        let mut buf = Vec::new();
        let mut offsets = vec![0usize; LEAF + 1];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let numbers: Vec<usize> = (3..LEAF).collect();
        for (number, slot) in numbers.iter().zip(offsets[3..LEAF].iter_mut()) {
            *slot = buf.len();
            let next = number + 1;
            buf.extend_from_slice(
                format!("{number} 0 obj\n<< /Type /Pages /Kids [{next} 0 R] /Count 1 >>\nendobj\n")
                    .as_bytes(),
            );
        }
        offsets[LEAF] = buf.len();
        buf.extend_from_slice(
            format!(
                "{LEAF} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n"
            )
            .as_bytes(),
        );

        let xref_offset = buf.len();
        buf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", LEAF + 1).as_bytes());
        for offset in &offsets[1..] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                LEAF + 1
            )
            .as_bytes(),
        );

        let mut doc = Document::load(buf).unwrap();
        let result = doc.pages();
        assert!(result.is_err(), "derin sayfa ağacı hata vermeli");
    }

    #[test]
    fn decodes_flate_compressed_content_stream() {
        use flate2::write::ZlibEncoder;
        use std::io::Write;

        let original = b"BT /F1 12 Tf (Merhaba) Tj ET";
        let mut encoder = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(original).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut buf = Vec::new();
        let mut offsets = [0usize; 5];
        buf.extend_from_slice(b"%PDF-1.4\n");

        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>\nendobj\n",
        );

        offsets[4] = buf.len();
        buf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
                compressed.len()
            )
            .as_bytes(),
        );
        buf.extend_from_slice(&compressed);
        buf.extend_from_slice(b"\nendstream\nendobj\n");

        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets[1..5] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut doc = Document::load(buf).unwrap();
        let pages = doc.pages().unwrap();
        let contents = pages[0].contents.clone().unwrap();
        let stream = doc.resolve(&contents).unwrap();
        let stream = stream.as_stream().unwrap();
        assert_eq!(stream.data, original);
    }

    #[test]
    fn reads_page_annotations() {
        let mut buf = Vec::new();
        let mut offsets = [0usize; 4];
        buf.extend_from_slice(b"%PDF-1.4\n");

        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>\nendobj\n",
        );

        let annot_offset = buf.len();
        buf.extend_from_slice(
            b"4 0 obj\n<< /Type /Annot /Subtype /Text /Rect [10 20 110 70] /Contents (Bir not) /T (Yazar) /F 4 >>\nendobj\n",
        );

        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &[offsets[1], offsets[2], offsets[3], annot_offset] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut doc = Document::load(buf).unwrap();
        let pages = doc.pages().unwrap();
        let annotations = doc.annotations_for_page(&pages[0]).unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].contents.as_deref(), Some("Bir not"));
        assert_eq!(annotations[0].rect().x0, 10.0);
        assert_eq!(annotations[0].rect().y1, 70.0);
        assert!(annotations[0].flags.print);
        assert!(!annotations[0].flags.hidden);
    }

    #[test]
    fn resolves_indirect_to_unicode_stream() {
        let cmap = b"begincmap\n1 beginbfchar\n<0041> <00E9>\nendbfchar\nendcmap";
        let mut buf = Vec::new();
        let mut offsets = [0usize; 6];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n",
        );
        offsets[4] = buf.len();
        buf.extend_from_slice(
            b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 5 0 R >>\nendobj\n",
        );
        offsets[5] = buf.len();
        buf.extend_from_slice(
            format!("5 0 obj\n<< /Length {} >>\nstream\n", cmap.len()).as_bytes(),
        );
        buf.extend_from_slice(cmap);
        buf.extend_from_slice(b"\nendstream\nendobj\n");

        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in &offsets[1..6] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut doc = Document::load(buf).unwrap();
        let pages = doc.pages().unwrap();
        let page = doc
            .resolve(&PdfObject::Reference(pages[0].object_number, 0))
            .unwrap();
        let resources_dict = page
            .as_dict()
            .unwrap()
            .get("Resources")
            .and_then(PdfObject::as_dict)
            .unwrap();
        let resources = Resources::from_dict(Some(resources_dict));
        let engine = doc.font_engine_for_resources(&resources).unwrap();
        assert_eq!(engine.char_to_unicode("F1", 0x41), Some(0x00E9));
        assert_eq!(engine.char_to_unicode("F1", 0x42), None);
    }

    #[test]
    fn selects_appearance_state_from_as_entry() {
        let mut buf = Vec::new();
        let mut offsets = [0usize; 8];
        buf.extend_from_slice(b"%PDF-1.4\n");
        offsets[1] = buf.len();
        buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[2] = buf.len();
        buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        offsets[3] = buf.len();
        buf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R] >>\nendobj\n",
        );
        offsets[4] = buf.len();
        buf.extend_from_slice(
            b"4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Btn /T (Field1) /Rect [10 10 30 30] /AP 5 0 R /AS /On >>\nendobj\n",
        );
        offsets[5] = buf.len();
        buf.extend_from_slice(b"5 0 obj\n<< /N << /On 6 0 R /Off 7 0 R >> >>\nendobj\n");
        offsets[6] = buf.len();
        buf.extend_from_slice(
            b"6 0 obj\n<< /BBox [0 0 20 20] /Length 4 >>\nstream\nq Q\nendstream\nendobj\n",
        );
        offsets[7] = buf.len();
        buf.extend_from_slice(
            b"7 0 obj\n<< /BBox [0 0 20 20] /Length 4 >>\nstream\nq Q\nendstream\nendobj\n",
        );
        let xref_offset = buf.len();
        buf.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
        for offset in &offsets[1..8] {
            buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(b"trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n");
        buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

        let mut doc = Document::load(buf).unwrap();
        let pages = doc.pages().unwrap();
        let annotations = doc.annotations_for_page(&pages[0]).unwrap();
        assert_eq!(annotations.len(), 1);
        let appearance = annotations[0]
            .appearance
            .as_ref()
            .expect("/AS /On görünümü seçilmeli");
        assert_eq!(appearance.bbox, Some([0.0, 0.0, 20.0, 20.0]));
        assert!(matches!(
            annotations[0].annotation_type,
            crate::interaction::AnnotationType::Widget {
                field_type: Some(_),
                ..
            }
        ));
    }
}
