//! stepcraft-render: the wgpu renderer for STEPcraft. See docs/SPEC.md.
//!
//! * Window-agnostic [`Renderer`] (anything with raw-window-handle handles; or headless).
//! * Everything is drawn on a fixed virtual canvas (1920x1080 by default) that is
//!   letterboxed into the window ([`Letterbox`]).
//! * Batched sprites: one instance per quad, one draw call per texture run; the
//!   notefield, procedural note skin and text all share one atlas.
//! * Procedural note skin ([`Shape`]) coloured by [`Quant`], rasterized with tiny-skia.
//! * [`NotefieldView`] for 4 or 8 columns, [`layout_fields`] for 1-4 fields side by side.
//! * Text via fontdue, screenshots via frame readback.
//!
//! ```no_run
//! # fn demo(window: std::sync::Arc<winit::window::Window>) -> stepcraft_render::Result<()> {
//! use stepcraft_render::*;
//! let mut r = Renderer::new(window, [1920, 1080], RenderConfig::default())?;
//! let font = r.load_font("brand/fonts/TitanOne-Regular.ttf")?;
//! let mut frame = r.begin_frame();
//! frame.rect(Rect::new(0.0, 0.0, 1920.0, 80.0), Color::hex(0x202030));
//! frame.text(font, "STEPcraft", [960.0, 10.0], &TextStyle::new(56.0).align(Align::Center));
//! frame.end()?;
//! # Ok(()) }
//! ```

mod atlas;
mod color;
mod error;
mod flat;
mod math;
mod notefield;
mod renderer;
mod shapes;
pub mod skin;
pub mod smskin;
mod sprite;
mod text;

pub use atlas::{AtlasRect, PackerMark, ShelfPacker};
pub use color::{Color, Quant};
pub use error::{RenderError, Result};
pub use flat::FLAT_ARROW_POLYGON;
pub use math::{ortho, transform_point, Letterbox, Rect, UvRect};
pub use notefield::{
    build_notefield, build_skinned, dance_rotation, layout_fields, Explosion, FieldLayout,
    HoldState, LaneView, NoteKind, NoteView, NotefieldView, DROPPED_COLOR, HOLD_COLOR, ROLL_COLOR,
};
pub use renderer::{mip_count, mip_size, BackendChoice, Frame, FrameStats, RenderConfig, Renderer};
pub use shapes::{
    rasterize, rasterize_skin, rounded_polygon, Image, NoteSkin, Shape, ShapeTable, SkinId,
    ARROW_POLYGON, BODY_TILE, BODY_WIDTH, NOTE_TEX,
};
pub use sprite::{Batch, Blend, DrawList, Instance, Sprite, TextureId};
pub use text::{measure as measure_text, Align, FontId, TextStyle};
pub use wgpu;
