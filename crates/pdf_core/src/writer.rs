//! PDF 1.7 classic writer.
//!
//! The writer emits a complete, self-contained PDF with indirect objects,
//! deterministic dictionary ordering, and a classic cross-reference table.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::interaction::annotation::{Annotation, AnnotationType, Destination};
use crate::object::{PdfObject, PdfStream};
use flate2::{write::ZlibEncoder, Compression};

/// Builds a PDF file from indirect objects.
#[derive(Debug, Default)]
pub struct PdfWriter {
    objects: BTreeMap<(u32, u16), PdfObject>,
    trailer: BTreeMap<String, PdfObject>,
}

/// High-level builder for a minimal catalog and page tree.
#[derive(Debug)]
pub struct PdfDocumentBuilder {
    writer: PdfWriter,
    next_object: u32,
    pages: Vec<u32>,
    annotations: BTreeMap<u32, Vec<u32>>,
    form_fields: Vec<u32>,
    /// İmza alanı sayısı (`/SigFlags` için).
    signature_field_count: usize,
    /// PDF/UA: yapı ağacı kökü ve ParentTree nesne numaraları.
    struct_tree_root: Option<u32>,
    parent_tree: Option<u32>,
    struct_elements: Vec<u32>,
    /// Yapı elemanlarının üst düğümü → alt düğüm numaraları.
    struct_children: BTreeMap<u32, Vec<u32>>,
    /// Kökün doğrudan alt düğümleri.
    top_level_elements: Vec<u32>,
    /// (yapı elemanı, sayfa) eşlemesi — ParentTree için.
    struct_element_pages: Vec<(u32, u32)>,
    /// Sayfa → `/StructParent` anahtarı.
    page_struct_parents: BTreeMap<u32, u32>,
    role_map: BTreeMap<String, String>,
    language: Option<String>,
    document_title: Option<String>,
    metadata: Option<u32>,
    /// Baskı renk profili: (ICC baytları, tanımlayıcı).
    output_intent: Option<(Vec<u8>, String)>,
}

impl PdfDocumentBuilder {
    /// Creates a document with reserved catalog object 1 and pages object 2.
    pub fn new() -> Self {
        Self {
            writer: PdfWriter::new(),
            next_object: 3,
            pages: Vec::new(),
            annotations: BTreeMap::new(),
            form_fields: Vec::new(),
            signature_field_count: 0,
            struct_tree_root: None,
            parent_tree: None,
            struct_elements: Vec::new(),
            struct_children: BTreeMap::new(),
            top_level_elements: Vec::new(),
            struct_element_pages: Vec::new(),
            page_struct_parents: BTreeMap::new(),
            role_map: BTreeMap::new(),
            language: None,
            document_title: None,
            metadata: None,
            output_intent: None,
        }
    }

    /// Baskı için ICC çıkış profilini (`/OutputIntent`) ayarlar.
    pub fn set_output_intent(
        &mut self,
        profile: impl Into<Vec<u8>>,
        identifier: impl Into<String>,
    ) {
        self.output_intent = Some((profile.into(), identifier.into()));
    }

    /// Belge dilini (`/Lang`) ayarlar. PDF/UA için zorunludur.
    pub fn set_language(&mut self, language: impl Into<String>) {
        self.language = Some(language.into());
    }

    /// Belge başlığını `/Info /Title` olarak ayarlar. PDF/UA için zorunludur.
    pub fn set_document_title(&mut self, title: impl Into<String>) {
        self.document_title = Some(title.into());
    }

    /// Standart dışı bir rolü standart bir role eşler (`/RoleMap`).
    pub fn set_role_mapping(&mut self, custom: impl Into<String>, standard: impl Into<String>) {
        self.role_map.insert(custom.into(), standard.into());
    }

    /// XMP metadata akışını (`/Metadata`) ekler.
    pub fn set_xmp_metadata(&mut self, xml: impl Into<Vec<u8>>) -> Result<()> {
        let number = self.allocate_object();
        self.writer.add_object(
            number,
            0,
            PdfObject::Stream(PdfStream {
                dict: BTreeMap::from([
                    ("Type".into(), PdfObject::Name("Metadata".into())),
                    ("Subtype".into(), PdfObject::Name("XML".into())),
                ]),
                data: xml.into(),
            }),
        )?;
        self.metadata = Some(number);
        Ok(())
    }

    /// Yapı ağacını etkinleştirir (`/MarkInfo`, `/StructTreeRoot`, `/ParentTree`).
    pub fn enable_tagging(&mut self) -> Result<()> {
        if self.struct_tree_root.is_some() {
            return Ok(());
        }
        let parent_tree = self.allocate_object();
        self.writer.add_object(
            parent_tree,
            0,
            PdfObject::Dictionary(BTreeMap::from([
                ("Type".into(), PdfObject::Name("NumberTree".into())),
                ("Nums".into(), PdfObject::Array(Vec::new())),
            ])),
        )?;
        let root = self.allocate_object();
        self.writer.add_object(
            root,
            0,
            PdfObject::Dictionary(BTreeMap::from([
                ("Type".into(), PdfObject::Name("StructTreeRoot".into())),
                ("K".into(), PdfObject::Array(Vec::new())),
                ("ParentTree".into(), PdfObject::Reference(parent_tree, 0)),
            ])),
        )?;
        self.parent_tree = Some(parent_tree);
        self.struct_tree_root = Some(root);
        Ok(())
    }

    /// İşaretli içerik (`BDC`/`EMC`) için bir yapı elemanı ekler.
    ///
    /// `mcid`, içerik akışındaki `/MCID` değeriyle eşleşmelidir. İçerik
    /// akışına `/Role << /MCID n >> BDC … EMC` operatörlerini çağrıcı
    /// eklemelidir.
    pub fn add_structure_element(
        &mut self,
        role: &str,
        mcid: u32,
        page_number: u32,
        alternative_text: Option<&str>,
    ) -> Result<u32> {
        self.add_structure_element_ex(role, mcid, page_number, None, alternative_text, None, None)
    }

    /// Hiyerarşik yapı elemanı ekler.
    ///
    /// `parent` verilirse eleman o yapı elemanının altına, aksi hâlde kökün
    /// altına eklenir. `actual_text` ve `expanded_text` sırasıyla
    /// `/ActualText` ve `/E` alanlarına yazılır.
    #[allow(clippy::too_many_arguments)]
    pub fn add_structure_element_ex(
        &mut self,
        role: &str,
        mcid: u32,
        page_number: u32,
        parent: Option<u32>,
        alternative_text: Option<&str>,
        actual_text: Option<&str>,
        expanded_text: Option<&str>,
    ) -> Result<u32> {
        let root = self
            .struct_tree_root
            .ok_or_else(|| Error::Other("enable_tagging() çağrılmalı".into()))?;
        if !self.pages.contains(&page_number) {
            return Err(Error::Other(format!(
                "page object {page_number} is not owned by this builder"
            )));
        }
        let parent = parent.unwrap_or(root);
        let number = self.allocate_object();
        let mut element = BTreeMap::from([
            ("Type".into(), PdfObject::Name("StructElem".into())),
            ("S".into(), PdfObject::Name(role.to_string())),
            ("P".into(), PdfObject::Reference(parent, 0)),
            ("K".into(), PdfObject::Integer(mcid as i64)),
            ("Pg".into(), PdfObject::Reference(page_number, 0)),
        ]);
        if let Some(text) = alternative_text {
            element.insert("Alt".into(), PdfObject::String(text.as_bytes().to_vec()));
        }
        if let Some(text) = actual_text {
            element.insert(
                "ActualText".into(),
                PdfObject::String(text.as_bytes().to_vec()),
            );
        }
        if let Some(text) = expanded_text {
            element.insert("E".into(), PdfObject::String(text.as_bytes().to_vec()));
        }
        self.writer
            .add_object(number, 0, PdfObject::Dictionary(element))?;
        self.struct_elements.push(number);
        self.struct_element_pages.push((number, page_number));
        self.struct_children.entry(parent).or_default().push(number);
        if parent == root {
            self.top_level_elements.push(number);
        }
        // Sayfanın /StructParent değerini ve ParentTree anahtarını kur.
        if !self.page_struct_parents.contains_key(&page_number) {
            let key = self.page_struct_parents.len() as u32;
            if let Some(PdfObject::Dictionary(page)) =
                self.writer.objects.get_mut(&(page_number, 0))
            {
                page.insert("StructParent".into(), PdfObject::Integer(key as i64));
            }
            self.page_struct_parents.insert(page_number, key);
        }
        self.update_parent_tree()?;
        Ok(number)
    }

    /// ParentTree `/Nums` dizisini sayfa anahtarlarıyla yeniler.
    fn update_parent_tree(&mut self) -> Result<()> {
        let Some(parent_tree) = self.parent_tree else {
            return Ok(());
        };
        let mut nums = Vec::new();
        let mut keys = self.page_struct_parents.iter().collect::<Vec<_>>();
        keys.sort_by_key(|(_, key)| **key);
        for (page, key) in keys {
            let references = self
                .struct_element_pages
                .iter()
                .filter(|(_, element_page)| element_page == page)
                .map(|(number, _)| PdfObject::Reference(*number, 0))
                .collect::<Vec<_>>();
            if !references.is_empty() {
                nums.push(PdfObject::Integer(*key as i64));
                nums.push(PdfObject::Array(references));
            }
        }
        self.writer.add_object(
            parent_tree,
            0,
            PdfObject::Dictionary(BTreeMap::from([
                ("Type".into(), PdfObject::Name("NumberTree".into())),
                ("Nums".into(), PdfObject::Array(nums)),
            ])),
        )
    }

    /// Adds a page and returns its indirect object number.
    pub fn add_page(
        &mut self,
        media_box: [f64; 4],
        resources: Option<PdfObject>,
        content: Option<Vec<u8>>,
    ) -> Result<u32> {
        let page_number = self.allocate_object();
        let content_reference = if let Some(data) = content {
            let stream_number = self.allocate_object();
            self.writer.add_object(
                stream_number,
                0,
                PdfObject::Stream(PdfStream {
                    dict: BTreeMap::new(),
                    data,
                }),
            )?;
            Some(PdfObject::Reference(stream_number, 0))
        } else {
            None
        };
        let mut page = BTreeMap::from([
            ("Type".into(), PdfObject::Name("Page".into())),
            ("Parent".into(), PdfObject::Reference(2, 0)),
            (
                "MediaBox".into(),
                PdfObject::Array(media_box.into_iter().map(real_object).collect()),
            ),
        ]);
        if let Some(resources) = resources {
            page.insert("Resources".into(), resources);
        }
        if let Some(contents) = content_reference {
            page.insert("Contents".into(), contents);
        }
        self.writer
            .add_object(page_number, 0, PdfObject::Dictionary(page))?;
        self.pages.push(page_number);
        Ok(page_number)
    }

    /// Adds an arbitrary indirect object and returns its object number.
    pub fn add_object(&mut self, object: PdfObject) -> Result<u32> {
        let number = self.allocate_object();
        self.writer.add_object(number, 0, object)?;
        Ok(number)
    }

    /// Adds an annotation dictionary to a page and returns its indirect number.
    pub fn add_annotation(&mut self, page_number: u32, annotation: PdfObject) -> Result<u32> {
        if !self.pages.contains(&page_number) {
            return Err(Error::Other(format!(
                "page object {page_number} is not owned by this builder"
            )));
        }
        let dictionary = annotation
            .as_dict()
            .ok_or_else(|| Error::Other("annotation must be a dictionary".into()))?;
        if !dictionary.contains_key("Subtype") || !dictionary.contains_key("Rect") {
            return Err(Error::Other(
                "annotation requires /Subtype and /Rect".into(),
            ));
        }
        let number = self.allocate_object();
        self.writer.add_object(number, 0, annotation)?;
        self.annotations
            .entry(page_number)
            .or_default()
            .push(number);
        Ok(number)
    }

    /// Belirli bir sayfaya imza alanı (widget) ekler ve döndürür.
    ///
    /// `signature_object`, `/V` ile bağlanacak `/Sig` sözlüğünün nesne numarasıdır.
    pub fn add_signature_field(
        &mut self,
        page_number: u32,
        rect: [f64; 4],
        field_name: &str,
        signature_object: u32,
    ) -> Result<u32> {
        if !self.pages.contains(&page_number) {
            return Err(Error::Other(format!(
                "page object {page_number} is not owned by this builder"
            )));
        }
        let field = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name("Sig".into())),
            (
                "T".into(),
                PdfObject::String(field_name.as_bytes().to_vec()),
            ),
            ("Rect".into(), rect_array(rect)),
            ("F".into(), PdfObject::Integer(4)),
            ("V".into(), PdfObject::Reference(signature_object, 0)),
        ]));
        let number = self.add_annotation(page_number, field)?;
        self.form_fields.push(number);
        self.signature_field_count += 1;
        Ok(number)
    }

    /// Adds a text field widget annotation to a page.
    pub fn add_text_field(
        &mut self,
        page_number: u32,
        name: impl Into<Vec<u8>>,
        rect: [f64; 4],
        value: impl Into<Vec<u8>>,
        default_appearance: impl Into<Vec<u8>>,
    ) -> Result<u32> {
        let annotation = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name("Tx".into())),
            ("Rect".into(), rect_array(rect)),
            ("T".into(), PdfObject::String(name.into())),
            ("V".into(), PdfObject::String(value.into())),
            ("DA".into(), PdfObject::String(default_appearance.into())),
        ]));
        let number = self.add_annotation(page_number, annotation)?;
        self.form_fields.push(number);
        Ok(number)
    }

    /// Adds a checkbox widget annotation to a page.
    pub fn add_checkbox(
        &mut self,
        page_number: u32,
        name: impl Into<Vec<u8>>,
        rect: [f64; 4],
        checked: bool,
    ) -> Result<u32> {
        let state = if checked { "Yes" } else { "Off" };
        let annotation = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name("Btn".into())),
            ("Rect".into(), rect_array(rect)),
            ("T".into(), PdfObject::String(name.into())),
            ("V".into(), PdfObject::Name(state.into())),
            ("AS".into(), PdfObject::Name(state.into())),
        ]));
        let number = self.add_annotation(page_number, annotation)?;
        self.form_fields.push(number);
        Ok(number)
    }

    /// Adds a radio-button group with one widget per option.
    pub fn add_radio_group(
        &mut self,
        page_number: u32,
        name: impl Into<Vec<u8>>,
        rects: Vec<[f64; 4]>,
        selected: Option<usize>,
    ) -> Result<Vec<u32>> {
        if rects.is_empty() || selected.is_some_and(|index| index >= rects.len()) {
            return Err(Error::Other(
                "radio group requires widgets and a valid selection".into(),
            ));
        }
        let parent_number = self.allocate_object();
        let name = name.into();
        let selected_state = selected.map(|index| format!("Opt{index}"));
        let mut kids = Vec::with_capacity(rects.len());
        let mut widget_numbers = Vec::with_capacity(rects.len());
        for (index, rect) in rects.into_iter().enumerate() {
            let state = format!("Opt{index}");
            let appearance = radio_appearance(&state)?;
            let widget_number = self.allocate_object();
            let widget = PdfObject::Dictionary(BTreeMap::from([
                ("Type".into(), PdfObject::Name("Annot".into())),
                ("Subtype".into(), PdfObject::Name("Widget".into())),
                ("Parent".into(), PdfObject::Reference(parent_number, 0)),
                ("Rect".into(), rect_array(rect)),
                (
                    "AS".into(),
                    PdfObject::Name(if selected_state.as_deref() == Some(state.as_str()) {
                        state.clone()
                    } else {
                        "Off".into()
                    }),
                ),
                ("AP".into(), appearance),
            ]));
            self.writer.add_object(widget_number, 0, widget)?;
            self.annotations
                .entry(page_number)
                .or_default()
                .push(widget_number);
            widget_numbers.push(widget_number);
            kids.push(PdfObject::Reference(widget_number, 0));
        }
        let parent = PdfObject::Dictionary(BTreeMap::from([
            ("FT".into(), PdfObject::Name("Btn".into())),
            ("Ff".into(), PdfObject::Integer(1 << 15)),
            ("T".into(), PdfObject::String(name)),
            (
                "V".into(),
                selected_state.map_or(PdfObject::Name("Off".into()), PdfObject::Name),
            ),
            ("Kids".into(), PdfObject::Array(kids)),
        ]));
        self.writer.add_object(parent_number, 0, parent)?;
        self.form_fields.push(parent_number);
        Ok(widget_numbers)
    }

    /// Adds a push-button widget annotation to a page.
    pub fn add_push_button(
        &mut self,
        page_number: u32,
        name: impl Into<Vec<u8>>,
        rect: [f64; 4],
        caption: impl Into<Vec<u8>>,
    ) -> Result<u32> {
        let annotation = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name("Btn".into())),
            ("Ff".into(), PdfObject::Integer(1 << 16)),
            ("Rect".into(), rect_array(rect)),
            ("T".into(), PdfObject::String(name.into())),
            ("TU".into(), PdfObject::String(caption.into())),
        ]));
        let number = self.add_annotation(page_number, annotation)?;
        self.form_fields.push(number);
        Ok(number)
    }

    /// Adds a combo-box choice widget with a selected value.
    pub fn add_combo_box(
        &mut self,
        page_number: u32,
        name: impl Into<Vec<u8>>,
        rect: [f64; 4],
        options: Vec<Vec<u8>>,
        selected: usize,
    ) -> Result<u32> {
        if options.is_empty() || selected >= options.len() {
            return Err(Error::Other(
                "combo box requires a non-empty valid selection".into(),
            ));
        }
        let selected_value = PdfObject::String(options[selected].clone());
        let annotation = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name("Ch".into())),
            ("Ff".into(), PdfObject::Integer(1 << 17)),
            ("Rect".into(), rect_array(rect)),
            ("T".into(), PdfObject::String(name.into())),
            (
                "Opt".into(),
                PdfObject::Array(options.into_iter().map(PdfObject::String).collect()),
            ),
            ("V".into(), selected_value),
        ]));
        let number = self.add_annotation(page_number, annotation)?;
        self.form_fields.push(number);
        Ok(number)
    }

    /// Adds a list-box choice widget with one or more selected options.
    pub fn add_list_box(
        &mut self,
        page_number: u32,
        name: impl Into<Vec<u8>>,
        rect: [f64; 4],
        options: Vec<Vec<u8>>,
        selected: Vec<usize>,
    ) -> Result<u32> {
        if options.is_empty()
            || selected.iter().any(|index| *index >= options.len())
            || selected.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(Error::Other(
                "list box requires ordered valid selections".into(),
            ));
        }
        let selected_values: Vec<PdfObject> = selected
            .iter()
            .map(|index| PdfObject::String(options[*index].clone()))
            .collect();
        let value = if selected_values.len() == 1 {
            selected_values.into_iter().next().unwrap()
        } else {
            PdfObject::Array(selected_values)
        };
        let annotation = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name("Ch".into())),
            ("Rect".into(), rect_array(rect)),
            ("T".into(), PdfObject::String(name.into())),
            (
                "Opt".into(),
                PdfObject::Array(options.into_iter().map(PdfObject::String).collect()),
            ),
            ("V".into(), value),
        ]));
        let number = self.add_annotation(page_number, annotation)?;
        self.form_fields.push(number);
        Ok(number)
    }

    /// Sets a trailer entry such as `Info` or `ID`.
    pub fn set_trailer_entry(&mut self, key: impl Into<String>, value: PdfObject) -> Result<()> {
        self.writer.set_trailer_entry(key, value)
    }

    /// Bir sayfanın açıklamalarını başka bir PDF'ten kopyalar (round-trip).
    ///
    /// Kaynak açıklamalar okunmuş [`Annotation`] modelleridir; her biri
    /// hedef PDF'te yeni bir dolaylı nesne olarak yeniden yazılır.
    ///
    /// Dönüş: yazılan nesne numaraları.
    pub fn copy_annotations_from(
        &mut self,
        page_number: u32,
        annotations: &[Annotation],
    ) -> Result<Vec<u32>> {
        let mut numbers = Vec::with_capacity(annotations.len());
        for annotation in annotations {
            let object = annotation_to_object(annotation);
            numbers.push(self.add_annotation(page_number, object)?);
        }
        Ok(numbers)
    }

    /// Bir form alanını okunmuş alan bilgilerinden yeniden yazar.
    ///
    /// Bu, `Document::catalog_info()` ile okunan form alanlarının PDF'e
    /// geri yazılmasını sağlar (AcroForm round-trip).
    pub fn add_form_field(
        &mut self,
        page_number: u32,
        field: &crate::interaction::catalog::FormField,
    ) -> Result<u32> {
        let mut dict: BTreeMap<String, PdfObject> = BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Widget".into())),
            ("FT".into(), PdfObject::Name(field.field_type.clone())),
            (
                "Rect".into(),
                rect_array(field.rect.unwrap_or([0.0, 0.0, 0.0, 0.0])),
            ),
        ]);
        if let Some(name) = &field.name {
            dict.insert("T".into(), PdfObject::String(name.as_bytes().to_vec()));
        }
        if let Some(value) = &field.value {
            dict.insert("V".into(), PdfObject::String(value.as_bytes().to_vec()));
        }
        if let Some(default) = &field.default_value {
            dict.insert("DV".into(), PdfObject::String(default.as_bytes().to_vec()));
        }
        if field.flags != 0 {
            dict.insert("Ff".into(), PdfObject::Integer(field.flags as i64));
        }
        let number = self.add_annotation(page_number, PdfObject::Dictionary(dict))?;
        self.form_fields.push(number);
        Ok(number)
    }

    /// Form alanlarının görünüm akışlarını (`/AP`) oluşturur.
    ///
    /// PDF'te metin alanlarının değeri `/AP` görünüm akışı olmadan görünmez
    /// (Acrobat `NeedAppearances` ile zorlar). Bu metot her alan için basit
    /// bir metin görünümü üretir.
    pub fn generate_field_appearances(&mut self, page_number: u32) -> Result<Vec<u32>> {
        // `/Annots` dizisi `finish` sırasında yazılır; o ana kadar builder'ın
        // kendi haritası kullanılmalıdır.
        let annot_numbers = self
            .annotations
            .get(&page_number)
            .cloned()
            .unwrap_or_default();

        // Her widget için gerekli verileri topla (self ödünç alınmadan).
        let mut pending: Vec<(u32, f64, f64, String)> = Vec::new();
        for number in &annot_numbers {
            let Some(PdfObject::Dictionary(dict)) = self.writer.objects.get(&(*number, 0)) else {
                continue;
            };
            if dict.get("Subtype").and_then(PdfObject::as_name) != Some("Widget") {
                continue;
            }
            let Some(PdfObject::Array(rect)) = dict.get("Rect") else {
                continue;
            };
            let rect_values: Vec<f64> = rect.iter().filter_map(PdfObject::as_real).collect();
            if rect_values.len() != 4 {
                continue;
            }
            let (x0, y0, x1, y1) = (
                rect_values[0],
                rect_values[1],
                rect_values[2],
                rect_values[3],
            );
            let width = (x1 - x0).abs();
            let height = (y1 - y0).abs();
            if width < 0.1 || height < 0.1 {
                continue;
            }
            let value = dict.get("V").map(display_value).unwrap_or_default();
            pending.push((*number, width, height, value));
        }

        // Görünüm akışlarını üret ve widget'lara bağla.
        let mut appearance_numbers = Vec::with_capacity(pending.len());
        for (number, width, height, value) in pending {
            let content = format!(
                "q 0.6 w 0 0 {:.2} {:.2} re S BT /Helv 10 Tf 2 {:.2} Td ({}) Tj ET Q",
                width,
                height,
                height * 0.25,
                value
                    .replace('\\', "\\\\")
                    .replace('(', "\\(")
                    .replace(')', "\\)")
            );
            let font_number = self.allocate_object();
            self.writer.add_object(
                font_number,
                0,
                PdfObject::Dictionary(BTreeMap::from([
                    ("Type".into(), PdfObject::Name("Font".into())),
                    ("Subtype".into(), PdfObject::Name("Type1".into())),
                    ("BaseFont".into(), PdfObject::Name("Helvetica".into())),
                ])),
            )?;

            let appearance = PdfObject::Stream(PdfStream {
                dict: BTreeMap::from([
                    ("Type".into(), PdfObject::Name("XObject".into())),
                    ("Subtype".into(), PdfObject::Name("Form".into())),
                    (
                        "BBox".into(),
                        PdfObject::Array(vec![
                            PdfObject::Real(0.0),
                            PdfObject::Real(0.0),
                            PdfObject::Real(width),
                            PdfObject::Real(height),
                        ]),
                    ),
                    (
                        "Resources".into(),
                        PdfObject::Dictionary(BTreeMap::from([(
                            "Font".into(),
                            PdfObject::Dictionary(BTreeMap::from([(
                                "Helv".into(),
                                PdfObject::Reference(font_number, 0),
                            )])),
                        )])),
                    ),
                ]),
                data: content.into_bytes(),
            });
            let appearance_number = self.allocate_object();
            self.writer.add_object(appearance_number, 0, appearance)?;

            if let Some(PdfObject::Dictionary(dict)) = self.writer.objects.get_mut(&(number, 0)) {
                dict.insert(
                    "AP".into(),
                    PdfObject::Dictionary(BTreeMap::from([(
                        "N".into(),
                        PdfObject::Reference(appearance_number, 0),
                    )])),
                );
            }
            appearance_numbers.push(appearance_number);
        }
        Ok(appearance_numbers)
    }

    /// Katalog için etiketleme, dil, başlık ve metadata girdilerini hazırlar.
    fn prepare_catalog_extras(&mut self, catalog: &mut BTreeMap<String, PdfObject>) -> Result<()> {
        if let Some(root) = self.struct_tree_root {
            for (parent, children) in &self.struct_children {
                if let Some(PdfObject::Dictionary(dict)) =
                    self.writer.objects.get_mut(&(*parent, 0))
                {
                    dict.insert(
                        "K".into(),
                        PdfObject::Array(
                            children
                                .iter()
                                .map(|number| PdfObject::Reference(*number, 0))
                                .collect(),
                        ),
                    );
                }
            }
            let top_level = self
                .top_level_elements
                .iter()
                .map(|number| PdfObject::Reference(*number, 0))
                .collect();
            if let Some(PdfObject::Dictionary(dict)) = self.writer.objects.get_mut(&(root, 0)) {
                dict.insert("K".into(), PdfObject::Array(top_level));
            }
            catalog.insert("StructTreeRoot".into(), PdfObject::Reference(root, 0));
            let mut mark_info = BTreeMap::from([("Marked".into(), PdfObject::Boolean(true))]);
            if self.document_title.is_some() {
                mark_info.insert("DisplayDocTitle".into(), PdfObject::Boolean(true));
            }
            catalog.insert("MarkInfo".into(), PdfObject::Dictionary(mark_info));
            if !self.role_map.is_empty() {
                catalog.insert(
                    "RoleMap".into(),
                    PdfObject::Dictionary(
                        self.role_map
                            .iter()
                            .map(|(custom, standard)| {
                                (custom.clone(), PdfObject::Name(standard.clone()))
                            })
                            .collect(),
                    ),
                );
            }
        }
        if let Some(language) = self.language.clone() {
            catalog.insert("Lang".into(), PdfObject::String(language.into_bytes()));
        }
        if let Some(title) = self.document_title.clone() {
            let info_number = self.allocate_object();
            self.writer.add_object(
                info_number,
                0,
                PdfObject::Dictionary(BTreeMap::from([(
                    "Title".into(),
                    PdfObject::String(title.into_bytes()),
                )])),
            )?;
            self.writer
                .set_trailer_entry("Info", PdfObject::Reference(info_number, 0))?;
        }
        if let Some((profile, identifier)) = self.output_intent.clone() {
            let channels = match profile.get(16..20) {
                Some(b"RGB ") => 3,
                Some(b"CMYK") => 4,
                Some(b"GRAY") => 1,
                _ => 3,
            };
            let profile_number = self.allocate_object();
            self.writer.add_object(
                profile_number,
                0,
                PdfObject::Stream(PdfStream {
                    dict: BTreeMap::from([("N".into(), PdfObject::Integer(channels))]),
                    data: profile,
                }),
            )?;
            catalog.insert(
                "OutputIntent".into(),
                PdfObject::Array(vec![PdfObject::Dictionary(BTreeMap::from([
                    ("Type".into(), PdfObject::Name("OutputIntent".into())),
                    ("S".into(), PdfObject::Name("GTS_PDFA1".into())),
                    (
                        "OutputConditionIdentifier".into(),
                        PdfObject::String(identifier.into_bytes()),
                    ),
                    (
                        "DestOutputProfile".into(),
                        PdfObject::Reference(profile_number, 0),
                    ),
                ]))]),
            );
        }
        if let Some(metadata) = self.metadata {
            catalog.insert("Metadata".into(), PdfObject::Reference(metadata, 0));
        }
        if !self.form_fields.is_empty() {
            let mut form = BTreeMap::from([
                (
                    "Fields".into(),
                    PdfObject::Array(
                        self.form_fields
                            .iter()
                            .map(|number| PdfObject::Reference(*number, 0))
                            .collect(),
                    ),
                ),
                ("NeedAppearances".into(), PdfObject::Boolean(true)),
            ]);
            if self.signature_field_count > 0 {
                form.insert("SigFlags".into(), PdfObject::Integer(3));
            }
            catalog.insert("AcroForm".into(), PdfObject::Dictionary(form));
        }
        Ok(())
    }

    /// Finishes a complete PDF with catalog, pages, and page tree.
    pub fn finish(mut self) -> Result<Vec<u8>> {
        for (page_number, annotation_numbers) in &self.annotations {
            let Some(PdfObject::Dictionary(page)) = self.writer.objects.get_mut(&(*page_number, 0))
            else {
                return Err(Error::Other(
                    "page object disappeared during writing".into(),
                ));
            };
            page.insert(
                "Annots".into(),
                PdfObject::Array(
                    annotation_numbers
                        .iter()
                        .map(|number| PdfObject::Reference(*number, 0))
                        .collect(),
                ),
            );
        }
        let kids = self
            .pages
            .iter()
            .map(|number| PdfObject::Reference(*number, 0))
            .collect();
        self.writer.add_object(
            2,
            0,
            PdfObject::Dictionary(BTreeMap::from([
                ("Type".into(), PdfObject::Name("Pages".into())),
                ("Kids".into(), PdfObject::Array(kids)),
                ("Count".into(), PdfObject::Integer(self.pages.len() as i64)),
            ])),
        )?;
        let mut catalog = BTreeMap::from([
            ("Type".into(), PdfObject::Name("Catalog".into())),
            ("Pages".into(), PdfObject::Reference(2, 0)),
        ]);
        self.prepare_catalog_extras(&mut catalog)?;
        self.writer
            .add_object(1, 0, PdfObject::Dictionary(catalog))?;
        self.writer
            .set_trailer_entry("Root", PdfObject::Reference(1, 0))?;
        // PDF/A ve imza doğrulaması için /ID gerekli.
        let id: [u8; 16] = rand::random();
        self.writer.set_trailer_entry(
            "ID",
            PdfObject::Array(vec![
                PdfObject::String(id.to_vec()),
                PdfObject::String(id.to_vec()),
            ]),
        )?;
        self.writer.finish()
    }

    /// Finishes a complete PDF with Standard encryption (ISO 32000-1, 7.6).
    ///
    /// The catalog, page tree and annotations are prepared exactly as in
    /// `finish()`; then every string and stream is encrypted with the
    /// per-object key derived from the file encryption key. The `/Encrypt`
    /// dictionary is written as an unencrypted indirect object and referenced
    /// from the trailer.
    pub fn finish_encrypted(
        mut self,
        builder: crate::encrypt::EncryptorBuilder,
    ) -> Result<Vec<u8>> {
        // Sayfa ağacı ve açıklamalar hazırlanır.
        for (page_number, annotation_numbers) in &self.annotations {
            let Some(PdfObject::Dictionary(page)) = self.writer.objects.get_mut(&(*page_number, 0))
            else {
                return Err(Error::Other(
                    "page object disappeared during writing".into(),
                ));
            };
            page.insert(
                "Annots".into(),
                PdfObject::Array(
                    annotation_numbers
                        .iter()
                        .map(|number| PdfObject::Reference(*number, 0))
                        .collect(),
                ),
            );
        }
        let kids: Vec<PdfObject> = self
            .pages
            .iter()
            .map(|n| PdfObject::Reference(*n, 0))
            .collect();
        let pages_number = self.allocate_object();
        self.writer.add_object(
            pages_number,
            0,
            PdfObject::Dictionary(BTreeMap::from([
                ("Type".into(), PdfObject::Name("Pages".into())),
                ("Kids".into(), PdfObject::Array(kids)),
                ("Count".into(), PdfObject::Integer(self.pages.len() as i64)),
            ])),
        )?;
        let mut catalog = BTreeMap::from([
            ("Type".into(), PdfObject::Name("Catalog".into())),
            ("Pages".into(), PdfObject::Reference(pages_number, 0)),
        ]);
        self.prepare_catalog_extras(&mut catalog)?;
        self.writer
            .add_object(1, 0, PdfObject::Dictionary(catalog))?;
        self.writer
            .set_trailer_entry("Root", PdfObject::Reference(1, 0))?;
        self.writer.finish_encrypted(builder)
    }

    fn allocate_object(&mut self) -> u32 {
        let number = self.next_object;
        self.next_object = self.next_object.saturating_add(1);
        number
    }
}

/// Bir PDF nesnesini okunabilir metne çevirir (form alanı değerleri için).
fn display_value(object: &PdfObject) -> String {
    match object {
        PdfObject::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        PdfObject::Name(name) => name.clone(),
        PdfObject::Integer(value) => value.to_string(),
        PdfObject::Real(value) => value.to_string(),
        PdfObject::Boolean(value) => value.to_string(),
        PdfObject::Null => String::new(),
        _ => String::new(),
    }
}

fn rect_array(rect: [f64; 4]) -> PdfObject {
    PdfObject::Array(rect.into_iter().map(real_object).collect())
}

/// Okunmuş bir [`Annotation`] modelini PDF nesnesine çevirir.
///
/// Bu, açıklamaların PDF'e geri yazılmasını (round-trip) sağlar.
fn annotation_to_object(annotation: &Annotation) -> PdfObject {
    let rect = annotation.rect();
    let mut dict: BTreeMap<String, PdfObject> = BTreeMap::from([
        ("Type".into(), PdfObject::Name("Annot".into())),
        (
            "Subtype".into(),
            PdfObject::Name(annotation_subtype(&annotation.annotation_type).into()),
        ),
        (
            "Rect".into(),
            rect_array([rect.x0, rect.y0, rect.x1, rect.y1]),
        ),
    ]);

    if let Some(contents) = &annotation.contents {
        dict.insert(
            "Contents".into(),
            PdfObject::String(contents.as_bytes().to_vec()),
        );
    }
    if annotation.border_width > 0.0 {
        dict.insert(
            "BS".into(),
            PdfObject::Dictionary(BTreeMap::from([(
                "W".into(),
                PdfObject::Real(annotation.border_width),
            )])),
        );
    }
    if annotation.flags.print {
        dict.insert("F".into(), PdfObject::Integer(4));
    }

    match &annotation.annotation_type {
        AnnotationType::Link { dest, .. } => {
            dict.insert("A".into(), destination_to_object(dest));
        }
        AnnotationType::Text {
            contents,
            author,
            open,
            ..
        } => {
            dict.insert(
                "Contents".into(),
                PdfObject::String(contents.as_bytes().to_vec()),
            );
            if let Some(author) = author {
                dict.insert("T".into(), PdfObject::String(author.as_bytes().to_vec()));
            }
            dict.insert("Open".into(), PdfObject::Boolean(*open));
        }
        AnnotationType::Ink { ink_list, .. } => {
            let strokes: Vec<PdfObject> = ink_list
                .iter()
                .map(|stroke| {
                    PdfObject::Array(
                        stroke
                            .iter()
                            .map(|point| {
                                PdfObject::Array(vec![
                                    PdfObject::Real(point[0]),
                                    PdfObject::Real(point[1]),
                                ])
                            })
                            .collect(),
                    )
                })
                .collect();
            dict.insert("InkList".into(), PdfObject::Array(strokes));
        }
        AnnotationType::FreeText {
            contents,
            font_size,
            ..
        } => {
            dict.insert(
                "Contents".into(),
                PdfObject::String(contents.as_bytes().to_vec()),
            );
            dict.insert(
                "DS".into(),
                PdfObject::String(format!("{font_size}").into_bytes()),
            );
        }
        AnnotationType::Popup { parent, .. } => {
            dict.insert(
                "Parent".into(),
                PdfObject::Reference(parent.obj_num, parent.gen),
            );
        }
        AnnotationType::Widget {
            field_name,
            field_type,
            ..
        } => {
            if let Some(name) = field_name {
                dict.insert("T".into(), PdfObject::String(name.as_bytes().to_vec()));
            }
            if let Some(kind) = field_type {
                dict.insert("FT".into(), PdfObject::Name(kind.clone()));
            }
        }
    }

    PdfObject::Dictionary(dict)
}

/// Açıklamanın PDF `/Subtype` değeri.
fn annotation_subtype(annotation_type: &AnnotationType) -> &'static str {
    match annotation_type {
        AnnotationType::Link { .. } => "Link",
        AnnotationType::Text { .. } => "Text",
        AnnotationType::Ink { .. } => "Ink",
        AnnotationType::FreeText { .. } => "FreeText",
        AnnotationType::Popup { .. } => "Popup",
        AnnotationType::Widget { .. } => "Widget",
    }
}

/// Bağlantı hedefini PDF eylem sözlüğüne çevirir.
fn destination_to_object(dest: &Destination) -> PdfObject {
    match dest {
        Destination::Page { page_number } => PdfObject::Array(vec![
            PdfObject::Integer(*page_number as i64),
            PdfObject::Name("Fit".into()),
        ]),
        Destination::XYZ {
            page,
            left,
            top,
            zoom,
        } => PdfObject::Array(vec![
            PdfObject::Integer(*page as i64),
            PdfObject::Name("XYZ".into()),
            PdfObject::Real(*left),
            PdfObject::Real(*top),
            match zoom {
                Some(z) => PdfObject::Real(*z),
                None => PdfObject::Null,
            },
        ]),
        Destination::Fit => PdfObject::Array(vec![PdfObject::Name("Fit".into())]),
        Destination::FitH { top } => {
            PdfObject::Array(vec![PdfObject::Name("FitH".into()), PdfObject::Real(*top)])
        }
        Destination::FitV { left } => {
            PdfObject::Array(vec![PdfObject::Name("FitV".into()), PdfObject::Real(*left)])
        }
        Destination::FitR { rect } => PdfObject::Array(vec![
            PdfObject::Name("FitR".into()),
            PdfObject::Real(rect.x0),
            PdfObject::Real(rect.y0),
            PdfObject::Real(rect.x1),
            PdfObject::Real(rect.y1),
        ]),
        Destination::FitB => PdfObject::Array(vec![PdfObject::Name("FitB".into())]),
        Destination::FitBH { top } => {
            PdfObject::Array(vec![PdfObject::Name("FitBH".into()), PdfObject::Real(*top)])
        }
        Destination::FitBV { left } => PdfObject::Array(vec![
            PdfObject::Name("FitBV".into()),
            PdfObject::Real(*left),
        ]),
    }
}

fn radio_appearance(state: &str) -> Result<PdfObject> {
    let mut normal = BTreeMap::new();
    normal.insert(
        "Off".into(),
        PdfObject::Stream(PdfStream {
            dict: BTreeMap::from([
                ("Type".into(), PdfObject::Name("XObject".into())),
                ("Subtype".into(), PdfObject::Name("Form".into())),
                ("BBox".into(), rect_array([0.0, 0.0, 20.0, 20.0])),
            ]),
            data: b"q 0 g 1 w 2 2 16 16 re S Q".to_vec(),
        }),
    );
    normal.insert(
        state.into(),
        PdfObject::Stream(PdfStream {
            dict: BTreeMap::from([
                ("Type".into(), PdfObject::Name("XObject".into())),
                ("Subtype".into(), PdfObject::Name("Form".into())),
                ("BBox".into(), rect_array([0.0, 0.0, 20.0, 20.0])),
            ]),
            data: b"q 0 g 1 w 2 2 16 16 re S 6 6 8 8 re f Q".to_vec(),
        }),
    );
    Ok(PdfObject::Dictionary(BTreeMap::from([(
        "N".into(),
        PdfObject::Dictionary(normal),
    )])))
}

impl Default for PdfDocumentBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfWriter {
    /// Creates an empty writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces an indirect object.
    pub fn add_object(&mut self, number: u32, generation: u16, object: PdfObject) -> Result<()> {
        if number == 0 {
            return Err(Error::Other("PDF object number 0 is reserved".into()));
        }
        self.objects.insert((number, generation), object);
        Ok(())
    }

    /// Sets a trailer entry such as `Root`, `Info`, or `ID`.
    pub fn set_trailer_entry(&mut self, key: impl Into<String>, value: PdfObject) -> Result<()> {
        let key = key.into();
        if key.is_empty() || key.bytes().any(|b| b <= 0x20 || b == b'/') {
            return Err(Error::Other("invalid PDF trailer key".into()));
        }
        self.trailer.insert(key, value);
        Ok(())
    }

    /// Serializes a complete PDF document.
    pub fn finish(&self) -> Result<Vec<u8>> {
        if self.objects.is_empty() {
            return Err(Error::Other("cannot write a PDF without objects".into()));
        }
        let max_number = self
            .objects
            .keys()
            .map(|(number, _)| *number)
            .max()
            .unwrap();
        let mut output = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![None; max_number as usize + 1];

        for ((number, generation), object) in &self.objects {
            offsets[*number as usize] = Some((output.len(), *generation));
            output.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
            serialize_object(object, &mut output)?;
            output.extend_from_slice(b"\nendobj\n");
        }

        let xref_offset = output.len();
        output.extend_from_slice(format!("xref\n0 {}\n", max_number + 1).as_bytes());
        output.extend_from_slice(b"0000000000 65535 f \n");
        for entry in offsets.iter().skip(1) {
            match entry {
                Some((offset, generation)) => {
                    if (*offset as u64) > 9_999_999_999 {
                        return Err(Error::Other(
                            "PDF xref offset exceeds classic table limit".into(),
                        ));
                    }
                    output
                        .extend_from_slice(format!("{offset:010} {generation:05} n \n").as_bytes());
                }
                None => output.extend_from_slice(b"0000000000 65535 f \n"),
            }
        }

        let mut trailer = self.trailer.clone();
        trailer.insert("Size".into(), PdfObject::Integer((max_number + 1) as i64));
        output.extend_from_slice(b"trailer\n");
        serialize_dictionary(&trailer, &mut output)?;
        output.extend_from_slice(format!("\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
        Ok(output)
    }

    /// Serializes the document with Standard encryption (ISO 32000-1, 7.6).
    ///
    /// All strings and streams are encrypted with the per-object key derived
    /// from the file encryption key. The `/Encrypt` dictionary is placed in the
    /// trailer and is itself written unencrypted.
    ///
    /// `builder` holds the encryption parameters (revision, passwords, `/P`).
    pub fn finish_encrypted(&self, builder: crate::encrypt::EncryptorBuilder) -> Result<Vec<u8>> {
        if self.objects.is_empty() {
            return Err(Error::Other("cannot write a PDF without objects".into()));
        }

        // The `/Encrypt` dictionary must be an indirect object, and it is
        // never encrypted itself.
        let encrypt_number = self
            .objects
            .keys()
            .map(|(number, _)| *number)
            .max()
            .unwrap_or(0)
            + 1;
        let (encryptor, encrypt_dict, id) = builder.build()?;

        let max_number = encrypt_number;
        let mut offsets = vec![None; max_number as usize + 1];

        // Pre-compute the object numbers so that the `/Encrypt` reference in
        // the trailer is correct.
        let mut output = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut written = BTreeMap::new();

        for ((number, generation), object) in &self.objects {
            offsets[*number as usize] = Some((output.len(), *generation));
            output.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
            let encrypted = encrypt_object(&encryptor, *number, *generation, object)?;
            serialize_object(&encrypted, &mut output)?;
            output.extend_from_slice(b"\nendobj\n");
            written.insert(*number, ());
        }

        // `/Encrypt` nesnesi şifrelenmez.
        offsets[encrypt_number as usize] = Some((output.len(), 0));
        output.extend_from_slice(format!("{encrypt_number} 0 obj\n").as_bytes());
        serialize_dictionary(&encrypt_dict, &mut output)?;
        output.extend_from_slice(b"\nendobj\n");

        let xref_offset = output.len();
        output.extend_from_slice(format!("xref\n0 {}\n", max_number + 1).as_bytes());
        output.extend_from_slice(b"0000000000 65535 f \n");
        for entry in offsets.iter().skip(1) {
            match entry {
                Some((offset, generation)) => {
                    if (*offset as u64) > 9_999_999_999 {
                        return Err(Error::Other(
                            "PDF xref offset exceeds classic table limit".into(),
                        ));
                    }
                    output
                        .extend_from_slice(format!("{offset:010} {generation:05} n \n").as_bytes());
                }
                None => output.extend_from_slice(b"0000000000 65535 f \n"),
            }
        }

        let mut trailer = self.trailer.clone();
        trailer.insert("Size".into(), PdfObject::Integer((max_number + 1) as i64));
        trailer.insert("Encrypt".into(), PdfObject::Reference(encrypt_number, 0));
        // `/ID` ilk elemanı anahtar türetmede kullanılır; ikinci eleman
        // değişiklik izleme için boş bırakılabilir.
        trailer.insert(
            "ID".into(),
            PdfObject::Array(vec![PdfObject::String(id.clone()), PdfObject::String(id)]),
        );
        output.extend_from_slice(b"trailer\n");
        serialize_dictionary(&trailer, &mut output)?;
        output.extend_from_slice(format!("\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
        Ok(output)
    }

    /// Serializes the document while Flate-compressing streams that do not
    /// already declare a filter.
    pub fn finish_with_flate_streams(&self) -> Result<Vec<u8>> {
        let mut compressed = Self {
            objects: self.objects.clone(),
            trailer: self.trailer.clone(),
        };
        for object in compressed.objects.values_mut() {
            if let PdfObject::Stream(stream) = object {
                if !stream.dict.contains_key("Filter") {
                    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                    std::io::Write::write_all(&mut encoder, &stream.data)?;
                    stream.data = encoder.finish()?;
                    stream
                        .dict
                        .insert("Filter".into(), PdfObject::Name("FlateDecode".into()));
                }
            }
        }
        compressed.finish()
    }

    /// Appends an incremental update to an existing PDF.
    ///
    /// Existing bytes are preserved verbatim. The writer emits the supplied
    /// objects, a sparse classic xref subsection, and a trailer linked to the
    /// previous revision through `/Prev`.
    pub fn finish_incremental(&self, base: &[u8]) -> Result<Vec<u8>> {
        if self.objects.is_empty() {
            return Err(Error::Other(
                "incremental update requires at least one object".into(),
            ));
        }
        let document = crate::Document::load(base.to_vec())?;
        let previous_startxref = find_last_startxref(base)?;
        let base_size = document
            .trailer()
            .get("Size")
            .and_then(PdfObject::as_int)
            .unwrap_or(0)
            .max(1) as u32;
        let max_number = self
            .objects
            .keys()
            .map(|(number, _)| *number)
            .max()
            .unwrap_or(0);
        let size = base_size.max(max_number.saturating_add(1));
        let mut output = base.to_vec();
        if !output.ends_with(b"\n") {
            output.push(b'\n');
        }
        let mut offsets = BTreeMap::new();
        for ((number, generation), object) in &self.objects {
            offsets.insert(*number, (output.len(), *generation));
            output.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
            serialize_object(object, &mut output)?;
            output.extend_from_slice(b"\nendobj\n");
        }

        let xref_offset = output.len();
        let numbers: Vec<u32> = offsets.keys().copied().collect();
        output.extend_from_slice(b"xref\n");
        let mut index = 0;
        while index < numbers.len() {
            let first = numbers[index];
            let mut end = index + 1;
            while end < numbers.len() && numbers[end] == numbers[end - 1] + 1 {
                end += 1;
            }
            output.extend_from_slice(format!("{first} {}\n", end - index).as_bytes());
            for number in &numbers[index..end] {
                let (offset, generation) = offsets[number];
                if (offset as u64) > 9_999_999_999 {
                    return Err(Error::Other(
                        "PDF xref offset exceeds classic table limit".into(),
                    ));
                }
                output.extend_from_slice(format!("{offset:010} {generation:05} n \n").as_bytes());
            }
            index = end;
        }

        let mut trailer = document.trailer().clone();
        for (key, value) in &self.trailer {
            trailer.insert(key.clone(), value.clone());
        }
        trailer.insert("Size".into(), PdfObject::Integer(size as i64));
        trailer.insert("Prev".into(), PdfObject::Integer(previous_startxref as i64));
        output.extend_from_slice(b"trailer\n");
        serialize_dictionary(&trailer, &mut output)?;
        output.extend_from_slice(format!("\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
        Ok(output)
    }

    /// Serializes a PDF using a PDF 1.5+ cross-reference stream.
    pub fn finish_with_xref_stream(&self) -> Result<Vec<u8>> {
        if self.objects.is_empty() {
            return Err(Error::Other("cannot write a PDF without objects".into()));
        }
        let max_object = self
            .objects
            .keys()
            .map(|(number, _)| *number)
            .max()
            .unwrap();
        let xref_number = max_object
            .checked_add(1)
            .ok_or_else(|| Error::Other("PDF object number overflow".into()))?;
        let size = xref_number
            .checked_add(1)
            .ok_or_else(|| Error::Other("PDF xref size overflow".into()))?;
        let mut output = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![None; size as usize];
        for ((number, generation), object) in &self.objects {
            offsets[*number as usize] = Some((output.len(), *generation));
            output.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
            serialize_object(object, &mut output)?;
            output.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = output.len();
        offsets[xref_number as usize] = Some((xref_offset, 0));
        let mut xref_data = Vec::with_capacity(size as usize * 11);
        for entry in offsets {
            match entry {
                Some((offset, generation)) => {
                    xref_data.push(1);
                    append_uint(&mut xref_data, offset as u64, 8);
                    append_uint(&mut xref_data, generation as u64, 2);
                }
                None => {
                    xref_data.push(0);
                    append_uint(&mut xref_data, 0, 8);
                    append_uint(&mut xref_data, 65_535, 2);
                }
            }
        }
        let mut dictionary = self.trailer.clone();
        dictionary.insert("Type".into(), PdfObject::Name("XRef".into()));
        dictionary.insert(
            "W".into(),
            PdfObject::Array(vec![
                PdfObject::Integer(1),
                PdfObject::Integer(8),
                PdfObject::Integer(2),
            ]),
        );
        dictionary.insert("Size".into(), PdfObject::Integer(i64::from(size)));
        output.extend_from_slice(format!("{xref_number} 0 obj\n").as_bytes());
        serialize_object(
            &PdfObject::Stream(PdfStream {
                dict: dictionary,
                data: xref_data,
            }),
            &mut output,
        )?;
        output.extend_from_slice(format!("\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
        Ok(output)
    }

    /// Serializes non-stream objects in a PDF 1.5 object stream and writes
    /// type-2 entries in a companion xref stream.
    pub fn finish_with_object_streams(&self) -> Result<Vec<u8>> {
        if self.objects.is_empty() {
            return Err(Error::Other("cannot write a PDF without objects".into()));
        }
        if self
            .objects
            .values()
            .any(|object| matches!(object, PdfObject::Stream(_)))
        {
            return Err(Error::Other(
                "object-stream output cannot pack stream objects".into(),
            ));
        }
        let max_object = self
            .objects
            .keys()
            .map(|(number, _)| *number)
            .max()
            .unwrap();
        let object_stream_number = max_object
            .checked_add(1)
            .ok_or_else(|| Error::Other("PDF object number overflow".into()))?;
        let xref_number = object_stream_number
            .checked_add(1)
            .ok_or_else(|| Error::Other("PDF object number overflow".into()))?;
        let size = xref_number
            .checked_add(1)
            .ok_or_else(|| Error::Other("PDF xref size overflow".into()))?;

        let mut header = Vec::new();
        let mut body = Vec::new();
        let mut indexes = BTreeMap::new();
        for (object_index, ((number, _generation), object)) in self.objects.iter().enumerate() {
            let offset = body.len();
            indexes.insert(*number, object_index);
            header.extend_from_slice(format!("{number} {offset} ").as_bytes());
            serialize_object(object, &mut body)?;
            body.push(b' ');
        }
        let first = header.len();
        header.extend_from_slice(&body);
        let object_stream = PdfObject::Stream(PdfStream {
            dict: BTreeMap::from([
                ("Type".into(), PdfObject::Name("ObjStm".into())),
                ("N".into(), PdfObject::Integer(self.objects.len() as i64)),
                ("First".into(), PdfObject::Integer(first as i64)),
            ]),
            data: header,
        });

        let mut output = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let object_stream_offset = output.len();
        output.extend_from_slice(format!("{object_stream_number} 0 obj\n").as_bytes());
        serialize_object(&object_stream, &mut output)?;
        output.extend_from_slice(b"\nendobj\n");
        let xref_offset = output.len();

        let mut xref_data = Vec::with_capacity(size as usize * 11);
        append_uint(&mut xref_data, 0, 1);
        append_uint(&mut xref_data, 0, 8);
        append_uint(&mut xref_data, 65_535, 2);
        for number in 1..object_stream_number {
            let index = indexes.get(&number).copied();
            match index {
                Some(index) => {
                    append_uint(&mut xref_data, 2, 1);
                    append_uint(&mut xref_data, object_stream_number as u64, 8);
                    append_uint(&mut xref_data, index as u64, 2);
                }
                None => {
                    append_uint(&mut xref_data, 0, 1);
                    append_uint(&mut xref_data, 0, 8);
                    append_uint(&mut xref_data, 65_535, 2);
                }
            }
        }
        append_uint(&mut xref_data, 1, 1);
        append_uint(&mut xref_data, object_stream_offset as u64, 8);
        append_uint(&mut xref_data, 0, 2);
        append_uint(&mut xref_data, 1, 1);
        append_uint(&mut xref_data, xref_offset as u64, 8);
        append_uint(&mut xref_data, 0, 2);

        let mut dictionary = self.trailer.clone();
        dictionary.insert("Type".into(), PdfObject::Name("XRef".into()));
        dictionary.insert(
            "W".into(),
            PdfObject::Array(vec![
                PdfObject::Integer(1),
                PdfObject::Integer(8),
                PdfObject::Integer(2),
            ]),
        );
        dictionary.insert("Size".into(), PdfObject::Integer(i64::from(size)));
        output.extend_from_slice(format!("{xref_number} 0 obj\n").as_bytes());
        serialize_object(
            &PdfObject::Stream(PdfStream {
                dict: dictionary,
                data: xref_data,
            }),
            &mut output,
        )?;
        output.extend_from_slice(format!("\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
        Ok(output)
    }
}

fn append_uint(output: &mut Vec<u8>, mut value: u64, width: usize) {
    let mut bytes = vec![0; width];
    for index in (0..width).rev() {
        bytes[index] = (value & 0xff) as u8;
        value >>= 8;
    }
    output.extend_from_slice(&bytes);
}

fn real_object(value: f64) -> PdfObject {
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        PdfObject::Integer(value as i64)
    } else {
        PdfObject::Real(value)
    }
}

fn find_last_startxref(data: &[u8]) -> Result<u64> {
    let marker = b"startxref";
    let position = data
        .windows(marker.len())
        .rposition(|window| window == marker)
        .ok_or_else(|| Error::InvalidXref("base PDF has no startxref".into()))?;
    let mut index = position + marker.len();
    while index < data.len() && data[index].is_ascii_whitespace() {
        index += 1;
    }
    let start = index;
    while index < data.len() && data[index].is_ascii_digit() {
        index += 1;
    }
    if start == index {
        return Err(Error::InvalidXref("base startxref has no offset".into()));
    }
    std::str::from_utf8(&data[start..index])
        .ok()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| Error::InvalidXref("base startxref offset is invalid".into()))
}

/// Bir PDF nesnesinin sifrelenmis halini uretir.
///
/// - Dize (string) degerleri nesne anahtariyla sifrelenir.
/// - Stream govdeleri sifrelenir; `/Length` guncellenir.
/// - Diger nesneler degistirilmez.
fn encrypt_object(
    encryptor: &crate::encrypt::Encryptor,
    number: u32,
    generation: u16,
    object: &PdfObject,
) -> Result<PdfObject> {
    Ok(match object {
        PdfObject::String(bytes) => {
            let encrypted = encryptor.encrypt_string(number, generation, bytes)?;
            PdfObject::String(encrypted)
        }
        PdfObject::Stream(stream) => {
            let encrypted = encryptor.encrypt_stream(number, generation, &stream.data)?;
            let mut dict = stream.dict.clone();
            dict.insert("Length".into(), PdfObject::Integer(encrypted.len() as i64));
            PdfObject::Stream(PdfStream {
                dict,
                data: encrypted,
            })
        }
        other => other.clone(),
    })
}

fn serialize_object(object: &PdfObject, output: &mut Vec<u8>) -> Result<()> {
    match object {
        PdfObject::Null => output.extend_from_slice(b"null"),
        PdfObject::Boolean(value) => {
            output.extend_from_slice(if *value { b"true" } else { b"false" })
        }
        PdfObject::Integer(value) => output.extend_from_slice(value.to_string().as_bytes()),
        PdfObject::Real(value) => {
            if !value.is_finite() {
                return Err(Error::Other("PDF real must be finite".into()));
            }
            output.extend_from_slice(format_real(*value).as_bytes());
        }
        PdfObject::String(value) => serialize_literal_string(value, output),
        PdfObject::Name(value) => serialize_name(value, output)?,
        PdfObject::Array(values) => {
            output.extend_from_slice(b"[");
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    output.push(b' ');
                }
                serialize_object(value, output)?;
            }
            output.extend_from_slice(b"]");
        }
        PdfObject::Dictionary(values) => serialize_dictionary(values, output)?,
        PdfObject::Stream(stream) => serialize_stream(stream, output)?,
        PdfObject::Reference(number, generation) => {
            output.extend_from_slice(format!("{number} {generation} R").as_bytes());
        }
    }
    Ok(())
}

fn serialize_dictionary(values: &BTreeMap<String, PdfObject>, output: &mut Vec<u8>) -> Result<()> {
    output.extend_from_slice(b"<<");
    for (key, value) in values {
        output.push(b' ');
        serialize_name(key, output)?;
        output.push(b' ');
        serialize_object(value, output)?;
    }
    output.extend_from_slice(b" >>");
    Ok(())
}

fn serialize_stream(stream: &PdfStream, output: &mut Vec<u8>) -> Result<()> {
    let mut dictionary = stream.dict.clone();
    dictionary.insert(
        "Length".into(),
        PdfObject::Integer(stream.data.len() as i64),
    );
    serialize_dictionary(&dictionary, output)?;
    output.extend_from_slice(b"\nstream\n");
    output.extend_from_slice(&stream.data);
    output.extend_from_slice(b"\nendstream");
    Ok(())
}

fn serialize_name(value: &str, output: &mut Vec<u8>) -> Result<()> {
    if value.is_empty() || value.bytes().any(|byte| byte <= 0x20 || byte == b'/') {
        return Err(Error::Other("invalid PDF name".into()));
    }
    output.push(b'/');
    for byte in value.bytes() {
        if matches!(
            byte,
            b'#' | b'%' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}'
        ) {
            output.extend_from_slice(format!("#{byte:02X}").as_bytes());
        } else {
            output.push(byte);
        }
    }
    Ok(())
}

fn serialize_literal_string(value: &[u8], output: &mut Vec<u8>) {
    output.push(b'(');
    for byte in value {
        match byte {
            b'(' | b')' | b'\\' => {
                output.push(b'\\');
                output.push(*byte);
            }
            b'\n' => output.extend_from_slice(b"\\n"),
            b'\r' => output.extend_from_slice(b"\\r"),
            _ => output.push(*byte),
        }
    }
    output.push(b')');
}

fn format_real(value: f64) -> String {
    let mut text = format!("{value:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" {
        "0".into()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    /// Sifreli PDF yazilir ve dogru parola ile okunabilir.
    #[test]
    fn writes_and_reads_encrypted_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page(
                [0.0, 0.0, 612.0, 792.0],
                None,
                Some(b"BT /F1 12 Tf (Sifreli) Tj ET".to_vec()),
            )
            .unwrap();

        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(4)
                    .owner_password("owner")
                    .user_password("user")
                    .id(b"0123456789abcdef".to_vec()),
            )
            .unwrap();

        // Sifreli belgenin trailer'inda /Encrypt olmali.
        assert!(bytes.windows(8).any(|w| w == b"/Encrypt"));

        // Dogru parola ile acilmali ve icerik cozulebilmeli.
        let mut doc = crate::Document::open(bytes, "user").unwrap();
        let pages = doc.pages().unwrap();
        assert_eq!(pages.len(), 1);
        let contents = pages[0].contents.clone().unwrap();
        let stream = doc.resolve(&contents).unwrap();
        let stream = stream.as_stream().unwrap();
        assert_eq!(stream.data, b"BT /F1 12 Tf (Sifreli) Tj ET");
    }

    /// Yanlis parola sifreli belgeyi acamaz.
    #[test]
    fn rejects_wrong_password_for_encrypted_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(4)
                    .user_password("dogru"),
            )
            .unwrap();
        assert!(crate::Document::open(bytes, "yanlis").is_err());
    }

    /// R3 (RC4 128-bit) sifreli belge yazilip okunabilir.
    #[test]
    fn writes_and_reads_r3_encrypted_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, Some(b"RC4 icerik".to_vec()))
            .unwrap();
        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(3)
                    .user_password("pw"),
            )
            .unwrap();
        let mut doc = crate::Document::open(bytes, "pw").unwrap();
        let pages = doc.pages().unwrap();
        let contents = pages[0].contents.clone().unwrap();
        let stream = doc.resolve(&contents).unwrap();
        let stream = stream.as_stream().unwrap();
        assert_eq!(stream.data, b"RC4 icerik");
    }

    /// R5 (AES-256) sifreli belge yazilip okunabilir.
    #[test]
    fn writes_and_reads_r5_encrypted_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page(
                [0.0, 0.0, 612.0, 792.0],
                None,
                Some(b"AES-256 korumali icerik".to_vec()),
            )
            .unwrap();
        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(5)
                    .user_password("pw")
                    .owner_password("owner"),
            )
            .unwrap();
        let mut doc = crate::Document::open(bytes, "pw").unwrap();
        let pages = doc.pages().unwrap();
        let contents = pages[0].contents.clone().unwrap();
        let stream = doc.resolve(&contents).unwrap();
        let stream = stream.as_stream().unwrap();
        assert_eq!(stream.data, b"AES-256 korumali icerik");
    }

    /// R6 (AES-256, sertleştirilmiş hash) sifreli belge yazilip okunabilir.
    #[test]
    fn writes_and_reads_r6_encrypted_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page(
                [0.0, 0.0, 612.0, 792.0],
                None,
                Some(b"R6 korumali icerik".to_vec()),
            )
            .unwrap();
        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(6)
                    .user_password("pw")
                    .owner_password("owner"),
            )
            .unwrap();
        let mut doc = crate::Document::open(bytes, "pw").unwrap();
        let pages = doc.pages().unwrap();
        let contents = pages[0].contents.clone().unwrap();
        let stream = doc.resolve(&contents).unwrap();
        let stream = stream.as_stream().unwrap();
        assert_eq!(stream.data, b"R6 korumali icerik");
    }

    /// R5/R6 belgeler yanlis parolayla acilamaz.
    #[test]
    fn rejects_wrong_password_for_r5_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, Some(b"gizli".to_vec()))
            .unwrap();
        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(6)
                    .user_password("dogru"),
            )
            .unwrap();
        assert!(crate::Document::open(bytes, "yanlis").is_err());
    }

    /// R2 (RC4 40-bit) sifreli belge yazilip okunabilir.
    #[test]
    fn writes_and_reads_r2_encrypted_document() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, Some(b"40-bit RC4".to_vec()))
            .unwrap();
        let bytes = builder
            .finish_encrypted(
                crate::encrypt::EncryptorBuilder::new()
                    .revision(2)
                    .user_password("pw"),
            )
            .unwrap();
        let mut doc = crate::Document::open(bytes, "pw").unwrap();
        let pages = doc.pages().unwrap();
        let contents = pages[0].contents.clone().unwrap();
        let stream = doc.resolve(&contents).unwrap();
        let stream = stream.as_stream().unwrap();
        assert_eq!(stream.data, b"40-bit RC4");
    }

    use super::*;
    use crate::interaction::annotation::{AnnotationId, AnnotationType, Destination, Rect};
    use crate::interaction::catalog::FormField;

    /// Okunan bir açıklamayı PDF'e geri yazar ve yeniden okur (round-trip).
    #[test]
    fn annotation_round_trip() {
        // 1. Kaynak: açıklama içeren bir PDF üret.
        let mut source = PdfDocumentBuilder::new();
        let page = source
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        source
            .add_annotation(
                page,
                PdfObject::Dictionary(BTreeMap::from([
                    ("Type".into(), PdfObject::Name("Annot".into())),
                    ("Subtype".into(), PdfObject::Name("Text".into())),
                    (
                        "Rect".into(),
                        PdfObject::Array(vec![
                            PdfObject::Integer(10),
                            PdfObject::Integer(20),
                            PdfObject::Integer(110),
                            PdfObject::Integer(70),
                        ]),
                    ),
                    (
                        "Contents".into(),
                        PdfObject::String("not al".as_bytes().to_vec()),
                    ),
                    ("T".into(), PdfObject::String("Yazar".as_bytes().to_vec())),
                ])),
            )
            .unwrap();
        let source_bytes = source.finish().unwrap();

        // 2. Kaynağı oku.
        let mut document = crate::Document::load(source_bytes.clone()).unwrap();
        let pages = document.pages().unwrap();
        let annotations = document.annotations_for_page(&pages[0]).unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].contents.as_deref(), Some("not al"));

        // 3. Okunan açıklamayı yeni bir PDF'e yaz.
        let mut target = PdfDocumentBuilder::new();
        let target_page = target
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        let written = target
            .copy_annotations_from(target_page, &annotations)
            .unwrap();
        assert_eq!(written.len(), 1);
        let target_bytes = target.finish().unwrap();

        // 4. Yeniden oku ve doğrula.
        let mut round_trip = crate::Document::load(target_bytes).unwrap();
        let pages = round_trip.pages().unwrap();
        let annotations = round_trip.annotations_for_page(&pages[0]).unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].contents.as_deref(), Some("not al"));
        assert_eq!(annotations[0].rect().x0, 10.0);
        assert_eq!(annotations[0].rect().y1, 70.0);
    }

    /// Link açıklamasının hedefi round-trip ile korunur.
    #[test]
    fn link_destination_round_trip() {
        let annotation = Annotation::new(
            AnnotationId { obj_num: 1, gen: 0 },
            AnnotationType::Link {
                rect: Rect::new(0.0, 0.0, 100.0, 20.0),
                dest: Destination::XYZ {
                    page: 3,
                    left: 10.0,
                    top: 700.0,
                    zoom: Some(1.5),
                },
                border_width: 1.0,
                border_style: crate::interaction::annotation::BorderStyle::Solid,
            },
        );
        let object = annotation_to_object(&annotation);
        let dict = object.as_dict().unwrap();
        assert_eq!(
            dict.get("Subtype").and_then(PdfObject::as_name),
            Some("Link")
        );
        let dest = dict.get("A").unwrap().as_array().unwrap();
        assert_eq!(dest[0].as_int(), Some(3));
        assert_eq!(dest[1].as_name(), Some("XYZ"));
        assert_eq!(dest[2].as_real(), Some(10.0));
        assert_eq!(dest[4].as_real(), Some(1.5));
    }

    /// Form alanı okunur, yeniden yazılır ve görünüm akışı üretilir.
    #[test]
    fn form_field_round_trip_with_appearance() {
        // Kaynak: metin alanı olan bir PDF.
        let mut source = PdfDocumentBuilder::new();
        let page = source
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        source
            .add_text_field(
                page,
                b"ad".to_vec(),
                [20.0, 700.0, 200.0, 730.0],
                "Değer".as_bytes().to_vec(),
                b"/Helv 12 Tf 0 g",
            )
            .unwrap();
        let source_bytes = source.finish().unwrap();

        // Oku.
        let mut document = crate::Document::load(source_bytes).unwrap();
        let info = document.catalog_info().unwrap();
        assert_eq!(info.form_fields.len(), 1);
        assert_eq!(info.form_fields[0].field_type, "Tx");
        assert_eq!(info.form_fields[0].name.as_deref(), Some("ad"));
        assert_eq!(info.form_fields[0].value.as_deref(), Some("Değer"));

        // Yeniden yaz ve görünüm akışı üret.
        let mut target = PdfDocumentBuilder::new();
        let target_page = target
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        for field in &info.form_fields {
            target.add_form_field(target_page, field).unwrap();
        }
        let appearances = target.generate_field_appearances(target_page).unwrap();
        assert_eq!(appearances.len(), 1);
        let bytes = target.finish().unwrap();

        // Doğrula.
        let mut round_trip = crate::Document::load(bytes).unwrap();
        let info = round_trip.catalog_info().unwrap();
        assert_eq!(info.form_fields.len(), 1);
        assert_eq!(info.form_fields[0].value.as_deref(), Some("Değer"));
    }

    /// Form alanı `/AP` görünüm akışı taşır.
    #[test]
    fn generated_field_has_appearance_stream() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        builder
            .add_text_field(
                page,
                b"ad".to_vec(),
                [20.0, 700.0, 200.0, 730.0],
                b"Test".to_vec(),
                b"/Helv 12 Tf 0 g",
            )
            .unwrap();
        builder.generate_field_appearances(page).unwrap();
        let bytes = builder.finish().unwrap();

        let mut document = crate::Document::load(bytes).unwrap();
        let pages = document.pages().unwrap();
        let page_object = document.get_object(pages[0].object_number, 0).unwrap();
        let annots = page_object.get("Annots").unwrap().as_array().unwrap();
        assert_eq!(annots.len(), 1);
        let annot = document.resolve(&annots[0]).unwrap();
        let dict = annot.as_dict().unwrap();
        assert!(dict.contains_key("AP"), "widget /AP taşımalı");
    }

    /// Boş form alanı değerleriyle de yazılabilir.
    #[test]
    fn writes_form_field_from_model() {
        let field = FormField {
            object_number: 0,
            field_type: "Tx".into(),
            name: Some("isim".into()),
            value: Some("Ali".into()),
            default_value: None,
            flags: 0,
            is_signature: false,
            rect: Some([20.0, 700.0, 200.0, 730.0]),
        };
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        let number = builder.add_form_field(page, &field).unwrap();
        assert!(number > 0);
        let bytes = builder.finish().unwrap();
        let mut document = crate::Document::load(bytes).unwrap();
        let info = document.catalog_info().unwrap();
        assert_eq!(info.form_fields.len(), 1);
        assert_eq!(info.form_fields[0].value.as_deref(), Some("Ali"));
    }

    #[test]
    fn writes_round_trippable_document() {
        let mut writer = PdfWriter::new();
        writer
            .add_object(
                1,
                0,
                PdfObject::Dictionary(BTreeMap::from([
                    ("Type".into(), PdfObject::Name("Catalog".into())),
                    ("Pages".into(), PdfObject::Reference(2, 0)),
                ])),
            )
            .unwrap();
        writer
            .add_object(
                2,
                0,
                PdfObject::Dictionary(BTreeMap::from([
                    ("Type".into(), PdfObject::Name("Pages".into())),
                    ("Count".into(), PdfObject::Integer(0)),
                    ("Kids".into(), PdfObject::Array(Vec::new())),
                ])),
            )
            .unwrap();
        writer
            .set_trailer_entry("Root", PdfObject::Reference(1, 0))
            .unwrap();
        let bytes = writer.finish().unwrap();
        let document = crate::Document::load(bytes).unwrap();
        assert_eq!(
            document.trailer().get("Root"),
            Some(&PdfObject::Reference(1, 0))
        );
    }

    #[test]
    fn stream_length_is_canonicalized() {
        let mut writer = PdfWriter::new();
        writer
            .add_object(
                1,
                0,
                PdfObject::Stream(PdfStream {
                    dict: BTreeMap::from([("Length".into(), PdfObject::Integer(999))]),
                    data: b"abc".to_vec(),
                }),
            )
            .unwrap();
        let bytes = writer.finish().unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("/Length 3"));
    }

    #[test]
    fn flate_compression_adds_filter_and_round_trips() {
        let mut writer = PdfWriter::new();
        writer
            .add_object(
                1,
                0,
                PdfObject::Stream(PdfStream {
                    dict: BTreeMap::new(),
                    data: b"repeated data repeated data repeated data".to_vec(),
                }),
            )
            .unwrap();
        let bytes = writer.finish_with_flate_streams().unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("/Filter /FlateDecode"));
        assert!(crate::Document::load(bytes).is_ok());
    }

    #[test]
    fn incremental_update_preserves_and_reopens_base_document() {
        let mut initial = PdfWriter::new();
        initial
            .add_object(
                1,
                0,
                PdfObject::Dictionary(BTreeMap::from([(
                    "Type".into(),
                    PdfObject::Name("Catalog".into()),
                )])),
            )
            .unwrap();
        initial
            .set_trailer_entry("Root", PdfObject::Reference(1, 0))
            .unwrap();
        let base = initial.finish().unwrap();

        let mut update = PdfWriter::new();
        update
            .add_object(
                1,
                0,
                PdfObject::Dictionary(BTreeMap::from([(
                    "Type".into(),
                    PdfObject::Name("Catalog".into()),
                )])),
            )
            .unwrap();
        update
            .add_object(3, 0, PdfObject::String(b"updated".to_vec()))
            .unwrap();
        let revised = update.finish_incremental(&base).unwrap();
        assert!(revised.len() > base.len());
        assert!(revised.windows(5).any(|window| window == b"/Prev"));
        let document = crate::Document::load(revised).unwrap();
        assert_eq!(
            document.trailer().get("Root"),
            Some(&PdfObject::Reference(1, 0))
        );
    }

    #[test]
    fn xref_stream_output_round_trips() {
        let mut writer = PdfWriter::new();
        writer
            .add_object(
                1,
                0,
                PdfObject::Dictionary(BTreeMap::from([(
                    "Type".into(),
                    PdfObject::Name("Catalog".into()),
                )])),
            )
            .unwrap();
        writer
            .set_trailer_entry("Root", PdfObject::Reference(1, 0))
            .unwrap();
        let bytes = writer.finish_with_xref_stream().unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("/Type /XRef"));
        let document = crate::Document::load(bytes).unwrap();
        assert_eq!(
            document.trailer().get("Root"),
            Some(&PdfObject::Reference(1, 0))
        );
    }

    #[test]
    fn object_stream_output_resolves_compressed_objects() {
        let mut writer = PdfWriter::new();
        writer
            .add_object(
                1,
                0,
                PdfObject::Dictionary(BTreeMap::from([(
                    "Type".into(),
                    PdfObject::Name("Catalog".into()),
                )])),
            )
            .unwrap();
        writer
            .add_object(2, 0, PdfObject::String(b"hello".to_vec()))
            .unwrap();
        writer
            .set_trailer_entry("Root", PdfObject::Reference(1, 0))
            .unwrap();
        let bytes = writer.finish_with_object_streams().unwrap();
        let mut document = crate::Document::load(bytes.clone()).unwrap();
        assert_eq!(
            document.resolve(&PdfObject::Reference(2, 0)).unwrap(),
            PdfObject::String(b"hello".to_vec())
        );
    }

    #[test]
    fn document_builder_creates_catalog_and_page_tree() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, Some(b"q Q".to_vec()))
            .unwrap();
        let bytes = builder.finish().unwrap();
        let mut document = crate::Document::load(bytes.clone()).unwrap();
        let pages = document.pages().unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
    }

    #[test]
    fn document_builder_writes_pdf_ua_structure() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page(
                [0.0, 0.0, 612.0, 792.0],
                None,
                Some(b"/P << /MCID 0 >> BDC BT (Merhaba) Tj ET EMC".to_vec()),
            )
            .unwrap();
        builder.set_language("tr-TR");
        builder.set_document_title("Erişilebilir belge");
        builder.enable_tagging().unwrap();
        builder
            .add_structure_element("P", 0, page, Some("Paragraf"))
            .unwrap();
        let bytes = builder.finish().unwrap();

        let mut document = crate::Document::load(bytes).unwrap();
        let catalog = document.catalog().unwrap();
        assert_eq!(
            catalog.get("Lang").and_then(PdfObject::as_string_bytes),
            Some("tr-TR".as_bytes())
        );
        let tree = document.structure_tree().unwrap().unwrap();
        assert!(tree.marked);
        assert!(tree.has_parent_tree);
        let paragraph = tree
            .elements
            .iter()
            .find(|element| element.structure_type.as_deref() == Some("P"))
            .expect("P yapı elemanı yazılmalı");
        assert_eq!(paragraph.marked_content_ids, vec![0]);
        assert_eq!(paragraph.alternative_text.as_deref(), Some("Paragraf"));
        assert_eq!(tree.element_for_mcid(0).unwrap().role.as_deref(), Some("P"));
    }

    #[test]
    fn document_builder_writes_deep_pdf_ua_structure() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page(
                [0.0, 0.0, 612.0, 792.0],
                None,
                Some(b"/Sect << /MCID 0 >> BDC /P << /MCID 1 >> BDC (Metin) Tj EMC EMC".to_vec()),
            )
            .unwrap();
        builder.set_language("en-US");
        builder.set_document_title("Başlık");
        builder.set_role_mapping("MyP", "P");
        builder.set_xmp_metadata(b"<xmp/>".to_vec()).unwrap();
        builder.enable_tagging().unwrap();
        let section = builder
            .add_structure_element_ex("Sect", 0, page, None, None, None, None)
            .unwrap();
        let paragraph = builder
            .add_structure_element_ex(
                "P",
                1,
                page,
                Some(section),
                None,
                Some("gerçek metin"),
                Some("genişletilmiş metin"),
            )
            .unwrap();
        let bytes = builder.finish().unwrap();

        let mut document = crate::Document::load(bytes).unwrap();
        let catalog = document.catalog().unwrap();
        assert!(catalog.contains_key("Metadata"));
        assert!(catalog.contains_key("RoleMap"));
        let mark_info = catalog
            .get("MarkInfo")
            .and_then(PdfObject::as_dict)
            .unwrap();
        assert_eq!(
            mark_info
                .get("DisplayDocTitle")
                .and_then(PdfObject::as_bool),
            Some(true)
        );
        assert!(document.catalog_info().unwrap().is_marked);

        let page_object = document.resolve(&PdfObject::Reference(page, 0)).unwrap();
        assert_eq!(
            page_object
                .as_dict()
                .unwrap()
                .get("StructParent")
                .and_then(PdfObject::as_int),
            Some(0)
        );

        let tree = document.structure_tree().unwrap().unwrap();
        let paragraph_element = tree
            .elements
            .iter()
            .find(|element| element.object_number == paragraph)
            .unwrap();
        assert_eq!(paragraph_element.marked_content_ids, vec![1]);
        assert_eq!(
            paragraph_element.actual_text.as_deref(),
            Some("gerçek metin")
        );
        assert_eq!(
            paragraph_element.expanded_text.as_deref(),
            Some("genişletilmiş metin")
        );
        let section_element = tree
            .elements
            .iter()
            .find(|element| element.object_number == section)
            .unwrap();
        assert_eq!(section_element.children, vec![paragraph]);
    }

    #[test]
    fn document_builder_writes_output_intent() {
        let profile = tintbox::profile::serialize::save_to_mem(
            &tintbox::profile::virtuals::build_srgb_profile(),
        )
        .unwrap();
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 100.0, 100.0], None, Some(b"q Q".to_vec()))
            .unwrap();
        builder.set_output_intent(profile.clone(), "sRGB");
        let bytes = builder.finish().unwrap();
        let mut document = crate::Document::load(bytes).unwrap();
        let catalog = document.catalog().unwrap();
        let intents = catalog
            .get("OutputIntent")
            .and_then(PdfObject::as_array)
            .expect("OutputIntent yazılmalı");
        assert_eq!(intents.len(), 1);
        let intent = intents[0].as_dict().unwrap();
        assert_eq!(
            intent.get("S").and_then(PdfObject::as_name),
            Some("GTS_PDFA1")
        );
        let profile_ref = intent.get("DestOutputProfile").cloned().unwrap();
        let profile_object = document.resolve(&profile_ref).unwrap();
        assert_eq!(profile_object.as_stream().unwrap().data, profile);
    }

    #[test]
    fn document_builder_writes_page_annotations() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        let annotation = PdfObject::Dictionary(BTreeMap::from([
            ("Type".into(), PdfObject::Name("Annot".into())),
            ("Subtype".into(), PdfObject::Name("Text".into())),
            (
                "Rect".into(),
                PdfObject::Array(vec![
                    PdfObject::Integer(10),
                    PdfObject::Integer(10),
                    PdfObject::Integer(30),
                    PdfObject::Integer(30),
                ]),
            ),
            ("Contents".into(), PdfObject::String(b"note".to_vec())),
        ]));
        builder.add_annotation(page, annotation).unwrap();
        let bytes = builder.finish().unwrap();
        let mut document = crate::Document::load(bytes).unwrap();
        let pages = document.pages().unwrap();
        let annotations = document.annotations_for_page(&pages[0]).unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].contents.as_deref(), Some("note"));
    }

    #[test]
    fn document_builder_writes_acroform_widgets() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        builder
            .add_text_field(
                page,
                b"name".to_vec(),
                [20.0, 700.0, 200.0, 730.0],
                b"Ada".to_vec(),
                b"/Helv 12 Tf 0 g".to_vec(),
            )
            .unwrap();
        builder
            .add_checkbox(page, b"approved".to_vec(), [20.0, 650.0, 40.0, 670.0], true)
            .unwrap();
        builder
            .add_push_button(
                page,
                b"submit".to_vec(),
                [20.0, 600.0, 100.0, 630.0],
                b"Submit".to_vec(),
            )
            .unwrap();
        builder
            .add_combo_box(
                page,
                b"country".to_vec(),
                [20.0, 550.0, 200.0, 580.0],
                vec![b"TR".to_vec(), b"US".to_vec()],
                0,
            )
            .unwrap();
        builder
            .add_list_box(
                page,
                b"languages".to_vec(),
                [220.0, 550.0, 400.0, 620.0],
                vec![b"Rust".to_vec(), b"Go".to_vec(), b"Zig".to_vec()],
                vec![0, 2],
            )
            .unwrap();
        let bytes = builder.finish().unwrap();
        let mut document = crate::Document::load(bytes).unwrap();
        let catalog = document.catalog().unwrap();
        assert!(catalog.contains_key("AcroForm"));
        let pages = document.pages().unwrap();
        let page_object = document.get_object(pages[0].object_number, 0).unwrap();
        let annots = page_object
            .get("Annots")
            .and_then(PdfObject::as_array)
            .unwrap();
        assert_eq!(annots.len(), 5);
    }

    #[test]
    fn document_builder_writes_radio_group_with_appearances() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page([0.0, 0.0, 612.0, 792.0], None, None)
            .unwrap();
        let widgets = builder
            .add_radio_group(
                page,
                b"choice".to_vec(),
                vec![[20.0, 500.0, 40.0, 520.0], [50.0, 500.0, 70.0, 520.0]],
                Some(1),
            )
            .unwrap();
        assert_eq!(widgets.len(), 2);
        let bytes = builder.finish().unwrap();
        let mut document = crate::Document::load(bytes.clone()).unwrap();
        let pages = document.pages().unwrap();
        let page_object = document.get_object(pages[0].object_number, 0).unwrap();
        let annots = page_object
            .get("Annots")
            .and_then(PdfObject::as_array)
            .unwrap();
        assert_eq!(annots.len(), 2);
        assert!(bytes.windows(3).any(|window| window == b"/AP"));
        assert!(widgets[0] > 0);
    }
}
