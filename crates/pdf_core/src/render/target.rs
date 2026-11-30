//! Render hedefi soyutu.
//!
//! `RenderTarget`, WebGL2 (WASM) ve test amaçlı sanal hedef arasındaki ortak
//! arayüzü tanımlar. `RenderEngine` bu arayüz üzerinden çizer; böylece testler
//! tarayıcı olmadan çalışabilir.

use crate::content::state::BlendMode;
use crate::render::geometry::{Color, Geometry, Vertex};
use crate::render::transform::Mat4;

/// Çizim çağrısı kaydı (TestRenderTarget için).
#[derive(Debug, Clone)]
pub struct DrawCall {
    pub geometry: Geometry,
    pub transform: Mat4,
}

/// Raster image draw record.
#[derive(Debug, Clone)]
pub struct ImageDrawCall {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub transform: Mat4,
}

/// Render hedefi arayüzü.
///
/// Hata modeli: hedef üzerinde başarısız olabilecek işlemler (`draw_image`
/// dokusu yüklemesi, WebGL kurulumu) `Result` döndürür. Böylece bir tarayıcı
/// hatası (shader derlenememesi, bağlam kaybı) Rust paniğine dönüşmez ve
/// WASM tarafında `Result<_, JsValue>` ile temiz bir hataya çevrilir.
pub trait RenderTarget {
    /// Viewport boyutunu ayarlar.
    fn viewport(&mut self, width: f32, height: f32);

    /// Renk tamponunu temizler.
    fn clear(&mut self, color: Color);

    /// Üçgen şiridini çizer.
    fn draw_triangles(&mut self, vertices: &[Vertex], color: Color, transform: &Mat4);

    /// Draws an RGBA8 image using the current transform.
    ///
    /// Doku yüklemesi başarısız olursa hata döner.
    fn draw_image(
        &mut self,
        width: u32,
        height: u32,
        data: &[u8],
        transform: &Mat4,
    ) -> Result<(), crate::error::Error>;

    /// Selects the PDF compositing mode for subsequent draw calls.
    fn set_blend_mode(&mut self, mode: BlendMode);

    /// Geçerli dönüşüm matrisini ayarlar.
    fn set_transform(&mut self, matrix: &Mat4);

    /// Toplam çizim çağrısı sayısı.
    fn draw_call_count(&self) -> usize;
}

/// Sanal render hedefi: tüm çizimleri bellekte kaydeder; testler içindir.
#[derive(Debug, Clone, Default)]
pub struct TestRenderTarget {
    pub clear_color: Option<Color>,
    pub draw_calls: Vec<DrawCall>,
    pub viewport_size: Option<(f32, f32)>,
    pub transform: Mat4,
    pub image_calls: Vec<ImageDrawCall>,
}

impl TestRenderTarget {
    pub fn new() -> Self {
        Self::default()
    }

    /// Son çizim çağrısını döndürür.
    pub fn last_call(&self) -> Option<&DrawCall> {
        self.draw_calls.last()
    }
}

impl RenderTarget for TestRenderTarget {
    fn viewport(&mut self, width: f32, height: f32) {
        self.viewport_size = Some((width, height));
    }

    fn clear(&mut self, color: Color) {
        self.clear_color = Some(color);
    }

    fn draw_triangles(&mut self, vertices: &[Vertex], color: Color, transform: &Mat4) {
        self.draw_calls.push(DrawCall {
            geometry: Geometry::StrokeTriangles {
                vertices: vertices.to_vec(),
                color,
            },
            transform: *transform,
        });
    }

    fn draw_image(
        &mut self,
        width: u32,
        height: u32,
        data: &[u8],
        transform: &Mat4,
    ) -> Result<(), crate::error::Error> {
        self.image_calls.push(ImageDrawCall {
            width,
            height,
            data: data.to_vec(),
            transform: *transform,
        });
        Ok(())
    }

    fn set_blend_mode(&mut self, _mode: BlendMode) {}

    fn set_transform(&mut self, matrix: &Mat4) {
        self.transform = *matrix;
    }

    fn draw_call_count(&self) -> usize {
        self.draw_calls.len()
    }
}

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
mod webgl {
    use super::*;
    use js_sys::{Float32Array, Uint8Array};
    use web_sys::{WebGl2RenderingContext, WebGlBuffer, WebGlProgram, WebGlTexture};

    /// WASM/WebGL2 render hedefi.
    pub struct WebGLRenderTarget {
        gl: WebGl2RenderingContext,
        program: WebGlProgram,
        buffer: WebGlBuffer,
        texture_program: WebGlProgram,
        texture_buffer: WebGlBuffer,
        texture: WebGlTexture,
        draw_calls: usize,
        transform: Mat4,
        /// Aktif blend modu — `draw_triangles`/`draw_image` bunu uygular.
        blend_mode: BlendMode,
    }

    impl WebGLRenderTarget {
        /// WebGL bağlamından yeni bir render hedefi oluşturur.
        ///
        /// Shader derleme/bağlama hataları ve nesne oluşturma hataları
        /// `Err` olarak döner; çağıran taraf hatayı `JsValue`'ya çevirebilir.
        /// Bu yol panik üretmez: WebGL bağlamı kaybı veya desteklenmeyen bir
        /// tarayıcı tüm görüntüleyiciyi düşürmemelidir.
        pub fn from_context(gl: WebGl2RenderingContext) -> Result<Self, crate::error::Error> {
            let program = create_program(
                &gl,
                r#"#version 300 es
                   in vec2 a_position;
                   in vec4 a_color;
                   uniform mat4 u_transform;
                   out vec4 v_color;
                   void main() {
                       gl_Position = u_transform * vec4(a_position, 0.0, 1.0);
                       v_color = a_color;
                   }"#,
                r#"#version 300 es
                   precision mediump float;
                   in vec4 v_color;
                   out vec4 out_color;
                   void main() { out_color = v_color; }"#,
            )
            .map_err(|e| crate::error::Error::Other(format!("WebGL renk shader'ı: {e}")))?;
            let texture_program = create_program(
                &gl,
                r#"#version 300 es
                   in vec2 a_position;
                   in vec2 a_uv;
                   uniform mat4 u_transform;
                   out vec2 v_uv;
                   void main() {
                       gl_Position = u_transform * vec4(a_position, 0.0, 1.0);
                       v_uv = a_uv;
                   }"#,
                r#"#version 300 es
                   precision mediump float;
                   in vec2 v_uv;
                   uniform sampler2D u_texture;
                   out vec4 out_color;
                   void main() { out_color = texture(u_texture, v_uv); }"#,
            )
            .map_err(|e| crate::error::Error::Other(format!("WebGL görüntü shader'ı: {e}")))?;
            let buffer = gl.create_buffer().ok_or_else(|| {
                crate::error::Error::Other("WebGL vertex buffer oluşturulamadı".into())
            })?;
            let texture_buffer = gl.create_buffer().ok_or_else(|| {
                crate::error::Error::Other("WebGL görüntü buffer'ı oluşturulamadı".into())
            })?;
            let texture = gl
                .create_texture()
                .ok_or_else(|| crate::error::Error::Other("WebGL dokusu oluşturulamadı".into()))?;
            Ok(Self {
                gl,
                program,
                buffer,
                texture_program,
                texture_buffer,
                texture,
                draw_calls: 0,
                transform: crate::render::transform::IDENTITY,
                blend_mode: BlendMode::Normal,
            })
        }

        /// Aktif blend modunun WebGL karşılığını uygular.
        fn apply_blend_func(&self) {
            let (src_rgb, dst_rgb, src_alpha, dst_alpha) = blend_factors(self.blend_mode);
            self.gl
                .blend_func_separate(src_rgb, dst_rgb, src_alpha, dst_alpha);
        }
    }

    fn create_program(
        gl: &WebGl2RenderingContext,
        vertex_source: &str,
        fragment_source: &str,
    ) -> Result<WebGlProgram, String> {
        let compile = |kind, source| {
            let shader = gl
                .create_shader(kind)
                .ok_or_else(|| "WebGL shader oluşturulamadı".to_string())?;
            gl.shader_source(&shader, source);
            gl.compile_shader(&shader);
            if gl
                .get_shader_parameter(&shader, WebGl2RenderingContext::COMPILE_STATUS)
                .as_bool()
                .unwrap_or(false)
            {
                Ok(shader)
            } else {
                Err(gl
                    .get_shader_info_log(&shader)
                    .unwrap_or_else(|| "WebGL shader derlenemedi".into()))
            }
        };
        let vertex = compile(WebGl2RenderingContext::VERTEX_SHADER, vertex_source)?;
        let fragment = compile(WebGl2RenderingContext::FRAGMENT_SHADER, fragment_source)?;
        let program = gl
            .create_program()
            .ok_or_else(|| "WebGL program oluşturulamadı".to_string())?;
        gl.attach_shader(&program, &vertex);
        gl.attach_shader(&program, &fragment);
        gl.link_program(&program);
        if gl
            .get_program_parameter(&program, WebGl2RenderingContext::LINK_STATUS)
            .as_bool()
            .unwrap_or(false)
        {
            Ok(program)
        } else {
            Err(gl
                .get_program_info_log(&program)
                .unwrap_or_else(|| "WebGL program bağlanamadı".into()))
        }
    }

    impl RenderTarget for WebGLRenderTarget {
        fn viewport(&mut self, width: f32, height: f32) {
            self.gl.viewport(0, 0, width as i32, height as i32);
        }

        fn clear(&mut self, color: Color) {
            self.gl.clear_color(color.r, color.g, color.b, color.a);
            self.gl.clear(WebGl2RenderingContext::COLOR_BUFFER_BIT);
        }

        fn draw_triangles(&mut self, vertices: &[Vertex], color: Color, transform: &Mat4) {
            if vertices.is_empty() {
                return;
            }
            // Vertex kendi rengini taşır; siyah bir vertex da meşru bir
            // renktir (siyah metin/çizgi çok yaygındır) ve değiştirilmez.
            let mut data = Vec::with_capacity(vertices.len() * 6);
            for vertex in vertices {
                data.extend_from_slice(&[
                    vertex.x,
                    vertex.y,
                    vertex.r,
                    vertex.g,
                    vertex.b,
                    vertex.a * color.a,
                ]);
            }
            let values = Float32Array::from(data.as_slice());
            self.gl.use_program(Some(&self.program));
            self.gl
                .bind_buffer(WebGl2RenderingContext::ARRAY_BUFFER, Some(&self.buffer));
            self.gl.buffer_data_with_array_buffer_view(
                WebGl2RenderingContext::ARRAY_BUFFER,
                &values,
                WebGl2RenderingContext::STREAM_DRAW,
            );
            let position = self.gl.get_attrib_location(&self.program, "a_position");
            let color_location = self.gl.get_attrib_location(&self.program, "a_color");
            self.gl.enable_vertex_attrib_array(position as u32);
            self.gl.vertex_attrib_pointer_with_i32(
                position as u32,
                2,
                WebGl2RenderingContext::FLOAT,
                false,
                24,
                0,
            );
            self.gl.enable_vertex_attrib_array(color_location as u32);
            self.gl.vertex_attrib_pointer_with_i32(
                color_location as u32,
                4,
                WebGl2RenderingContext::FLOAT,
                false,
                24,
                8,
            );
            if let Some(location) = self.gl.get_uniform_location(&self.program, "u_transform") {
                self.gl
                    .uniform_matrix4fv_with_f32_array(Some(&location), false, transform);
            }
            self.gl.enable(WebGl2RenderingContext::BLEND);
            self.apply_blend_func();
            self.gl
                .draw_arrays(WebGl2RenderingContext::TRIANGLES, 0, vertices.len() as i32);
            self.draw_calls += 1;
        }

        fn draw_image(
            &mut self,
            width: u32,
            height: u32,
            data: &[u8],
            transform: &Mat4,
        ) -> Result<(), crate::error::Error> {
            // WebGL dokusu RGBA8 bekler. Gri (1 kanal) ve RGB (3 kanal)
            // veriler sessizce atılmak yerine RGBA'ya genişletilir.
            let rgba = match data.len() {
                n if n == width as usize * height as usize * 4 => None,
                n if n == width as usize * height as usize * 3 => {
                    let mut out = Vec::with_capacity(n / 3 * 4);
                    for pixel in data.as_chunks::<3>().0 {
                        out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
                    }
                    Some(out)
                }
                n if n == width as usize * height as usize => {
                    let mut out = Vec::with_capacity(n * 4);
                    for &g in data {
                        out.extend_from_slice(&[g, g, g, 255]);
                    }
                    Some(out)
                }
                // Boyut beklenen biçimde değil: çizim atlanır (hata değil).
                _ => return Ok(()),
            };
            let rgba = rgba.as_deref().unwrap_or(data);

            let vertices: [f32; 24] = [
                0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0,
                1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0,
            ];
            let values = Float32Array::from(vertices.as_slice());
            let bytes = Uint8Array::from(rgba);
            self.gl.use_program(Some(&self.texture_program));
            self.gl.bind_buffer(
                WebGl2RenderingContext::ARRAY_BUFFER,
                Some(&self.texture_buffer),
            );
            self.gl.buffer_data_with_array_buffer_view(
                WebGl2RenderingContext::ARRAY_BUFFER,
                &values,
                WebGl2RenderingContext::STATIC_DRAW,
            );
            self.gl.active_texture(WebGl2RenderingContext::TEXTURE0);
            self.gl
                .bind_texture(WebGl2RenderingContext::TEXTURE_2D, Some(&self.texture));
            self.gl
                .tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
                    WebGl2RenderingContext::TEXTURE_2D,
                    0,
                    WebGl2RenderingContext::RGBA as i32,
                    width as i32,
                    height as i32,
                    0,
                    WebGl2RenderingContext::RGBA,
                    WebGl2RenderingContext::UNSIGNED_BYTE,
                    Some(&bytes.to_vec()),
                )
                .map_err(|_| {
                    crate::error::Error::Other("WebGL görüntü dokusu yüklenemedi".into())
                })?;
            self.gl.tex_parameteri(
                WebGl2RenderingContext::TEXTURE_2D,
                WebGl2RenderingContext::TEXTURE_MIN_FILTER,
                WebGl2RenderingContext::LINEAR as i32,
            );
            let position = self
                .gl
                .get_attrib_location(&self.texture_program, "a_position");
            let uv = self.gl.get_attrib_location(&self.texture_program, "a_uv");
            self.gl.enable_vertex_attrib_array(position as u32);
            self.gl.vertex_attrib_pointer_with_i32(
                position as u32,
                2,
                WebGl2RenderingContext::FLOAT,
                false,
                16,
                0,
            );
            self.gl.enable_vertex_attrib_array(uv as u32);
            self.gl.vertex_attrib_pointer_with_i32(
                uv as u32,
                2,
                WebGl2RenderingContext::FLOAT,
                false,
                16,
                8,
            );
            if let Some(location) = self
                .gl
                .get_uniform_location(&self.texture_program, "u_transform")
            {
                self.gl
                    .uniform_matrix4fv_with_f32_array(Some(&location), false, transform);
            }
            self.gl.draw_arrays(WebGl2RenderingContext::TRIANGLES, 0, 6);
            self.draw_calls += 1;
            Ok(())
        }

        fn set_blend_mode(&mut self, mode: BlendMode) {
            self.blend_mode = mode;
            self.gl.enable(WebGl2RenderingContext::BLEND);
            self.apply_blend_func();
        }

        fn set_transform(&mut self, matrix: &Mat4) {
            self.transform = *matrix;
        }

        fn draw_call_count(&self) -> usize {
            self.draw_calls
        }
    }

    /// PDF blend modlarını WebGL `blendFunc`/`blendFuncSeparate` karşılıklarına
    /// eşler (ISO 32000-1 Tablo 136).
    ///
    /// WebGL, PDF'in ayrı kaynak/renk ayrımı yerine `blendFunc` kullanır;
    /// `blendFuncSeparate` ile desteklenmeyen modlar en yakın eşdeğere
    /// indirgenir.
    fn blend_factors(mode: BlendMode) -> (u32, u32, u32, u32) {
        use WebGl2RenderingContext as Gl;
        match mode {
            BlendMode::Normal => (
                Gl::SRC_ALPHA,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Multiply => (
                Gl::DST_COLOR,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::DST_COLOR,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Screen => (
                Gl::ONE,
                Gl::ONE_MINUS_SRC_COLOR,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Overlay => (
                Gl::DST_COLOR,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::SRC_ALPHA,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Darken => (
                Gl::DST_COLOR,
                Gl::ONE_MINUS_SRC_COLOR,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Lighten => (
                Gl::SRC_COLOR,
                Gl::ONE_MINUS_SRC_COLOR,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::ColorDodge => (
                Gl::SRC_ALPHA,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::ColorBurn => (
                Gl::SRC_ALPHA,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::HardLight => (
                Gl::DST_COLOR,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::SoftLight => (
                Gl::DST_COLOR,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Difference => (Gl::ONE, Gl::ONE, Gl::ONE, Gl::ONE),
            // Ayrılmaz (non-separable) modlar Hue/Saturation/Color/Luminosity
            // WebGL sabit fonksiyonlu blend ile ifade edilemez; çoklu geçiş
            // gerektirir. Bu hedefte Normal'e indirgenir — kanonik uygulama
            // ender::raster::SoftwareRasterizer tarafındadır.
            BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => (
                Gl::SRC_ALPHA,
                Gl::ONE_MINUS_SRC_ALPHA,
                Gl::ONE,
                Gl::ONE_MINUS_SRC_ALPHA,
            ),
            BlendMode::Exclusion => (Gl::ONE, Gl::ONE, Gl::ONE, Gl::ONE),
        }
    }
}

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
pub use webgl::WebGLRenderTarget;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::transform::IDENTITY;

    #[test]
    fn test_target_records_calls() {
        let mut target = TestRenderTarget::new();
        target.viewport(800.0, 600.0);
        target.clear(Color::black());
        target.draw_triangles(&[], Color::black(), &IDENTITY);

        assert_eq!(target.viewport_size, Some((800.0, 600.0)));
        assert_eq!(target.clear_color, Some(Color::black()));
        assert_eq!(target.draw_call_count(), 1);
    }
}
