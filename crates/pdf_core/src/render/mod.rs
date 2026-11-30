//! Render motoru modülü.
//!
//! Faz 2'nin ürettiği `DisplayList`'i cihaz bağımsız bir şekilde çizer.
//! WebGL2 (WASM) ve test amaçlı sanal hedef desteklenir.
//!
//! ```text
//! render::engine     RenderEngine / DocumentRenderer
//! render::geometry   Path/Metin → VertexBuffer (Fill/Stroke/Text)
//! render::target     RenderTarget soyutu + TestRenderTarget + WebGLRenderTarget
//! render::transform  PDF cihaz uzayı → clip uzayı (ortho)
//! ```

pub mod engine;
pub mod geometry;
pub mod postscript;
pub mod raster;
pub mod shading;
pub mod target;
pub mod transform;

pub use engine::{DocumentRenderer, RenderEngine};
pub use geometry::{Color, Geometry, Vertex};
pub use postscript::{Calculator, CalculatorError};
pub use raster::SoftwareRasterizer;
pub use shading::shading_geometry;
pub use target::{DrawCall, RenderTarget, TestRenderTarget};
pub use transform::{ortho, page_to_clip, transform_point, Mat4};
