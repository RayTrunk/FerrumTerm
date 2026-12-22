use std::{mem, ptr};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};

use crate::display::SizeInfo;
use crate::display::color::Rgb;
use crate::gl;
use crate::gl::types::*;
use crate::renderer::shader::{ShaderProgram, ShaderVersion};
use crate::renderer::{Error, GlExtensions};

const ICON_SHADER_F: &str = include_str!("../../res/icon.f.glsl");
const ICON_SHADER_V: &str = include_str!("../../res/icon.v.glsl");

const TERMINAL_SVG: &str = include_str!("../../res/icons/terminal.svg");
const PLUS_SVG: &str = include_str!("../../res/icons/plus.svg");
const CLOSE_SVG: &str = include_str!("../../res/icons/x.svg");
const SETTINGS_SVG: &str = include_str!("../../res/icons/settings.svg");
const CHEVRON_DOWN_SVG: &str = include_str!("../../res/icons/chevron-down.svg");
const CHEVRON_LEFT_SVG: &str = include_str!("../../res/icons/chevron-left.svg");
const CHEVRON_RIGHT_SVG: &str = include_str!("../../res/icons/chevron-right.svg");
const PALETTE_SVG: &str = include_str!("../../res/icons/palette.svg");
const TYPE_SVG: &str = include_str!("../../res/icons/type.svg");
const TEXT_CURSOR_SVG: &str = include_str!("../../res/icons/text-cursor.svg");
const APP_WINDOW_SVG: &str = include_str!("../../res/icons/app-window.svg");
const INFO_SVG: &str = include_str!("../../res/icons/info.svg");
const KEYBOARD_SVG: &str = include_str!("../../res/icons/keyboard.svg");

/// Logical base icon size in points (16x16 at 1x scale, 32x32 at 2x scale).
const BASE_ICON_SIZE_PX: f32 = 16.0;
const MIN_ICON_SIZE_PX: f32 = 8.0;
const MAX_ICON_SIZE_PX: f32 = 256.0;

/// Bundled Iconify Lucide UI icon identifiers.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum IconId {
    Terminal = 0,
    Plus = 1,
    Close = 2,
    Settings = 3,
    ChevronDown = 4,
    ChevronLeft = 5,
    ChevronRight = 6,
    Palette = 7,
    TypeFace = 8,
    TextCursor = 9,
    AppWindow = 10,
    Info = 11,
    Keyboard = 12,
}

impl IconId {
    const ALL: [Self; 13] = [
        Self::Terminal,
        Self::Plus,
        Self::Close,
        Self::Settings,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::Palette,
        Self::TypeFace,
        Self::TextCursor,
        Self::AppWindow,
        Self::Info,
        Self::Keyboard,
    ];

    const COUNT: usize = Self::ALL.len();

    #[inline]
    fn index(self) -> usize {
        self as usize
    }

    #[inline]
    fn svg(self) -> &'static str {
        match self {
            Self::Terminal => TERMINAL_SVG,
            Self::Plus => PLUS_SVG,
            Self::Close => CLOSE_SVG,
            Self::Settings => SETTINGS_SVG,
            Self::ChevronDown => CHEVRON_DOWN_SVG,
            Self::ChevronLeft => CHEVRON_LEFT_SVG,
            Self::ChevronRight => CHEVRON_RIGHT_SVG,
            Self::Palette => PALETTE_SVG,
            Self::TypeFace => TYPE_SVG,
            Self::TextCursor => TEXT_CURSOR_SVG,
            Self::AppWindow => APP_WINDOW_SVG,
            Self::Info => INFO_SVG,
            Self::Keyboard => KEYBOARD_SVG,
        }
    }
}

/// Rasterize an SVG document into premultiplied RGBA8 pixels at `size_px x size_px`.
pub fn rasterize_svg(svg: &str, size_px: u32) -> Result<Vec<u8>, String> {
    if size_px == 0 {
        return Err("icon size_px must be greater than zero".to_string());
    }

    let options = Options::default();
    let tree = Tree::from_str(svg, &options).map_err(|err| format!("invalid SVG: {err}"))?;
    let svg_size = tree.size();
    if svg_size.width() <= 0.0 || svg_size.height() <= 0.0 {
        return Err("SVG has non-positive dimensions".to_string());
    }

    let mut pixmap = Pixmap::new(size_px, size_px)
        .ok_or_else(|| format!("failed to allocate {size_px}x{size_px} pixmap"))?;

    let scale_x = size_px as f32 / svg_size.width();
    let scale_y = size_px as f32 / svg_size.height();
    let transform = Transform::from_scale(scale_x, scale_y);

    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Ok(pixmap.take())
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct IconVertex {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
}

/// GPU renderer for rasterized SVG UI icons.
#[derive(Debug)]
pub struct IconRenderer {
    program: ShaderProgram,
    u_icon_tex: GLint,
    u_color: GLint,
    vao: GLuint,
    vbo: GLuint,
    textures: [GLuint; IconId::COUNT],
    rasterized_size_px: u32,
    is_glsl3: bool,
    dual_source_blending: bool,
}

impl IconRenderer {
    /// Initialize OpenGL resources and upload 1x DPI icon textures.
    pub fn new(shader_version: ShaderVersion, dual_source_blending: bool) -> Result<Self, Error> {
        let is_glsl3 = matches!(shader_version, ShaderVersion::Glsl3);
        let dual_source_blending = if is_glsl3 {
            dual_source_blending
        } else {
            dual_source_blending
                && (GlExtensions::contains("GL_EXT_blend_func_extended")
                    || GlExtensions::contains("GL_ARB_blend_func_extended"))
        };

        let program = ShaderProgram::new(shader_version, None, ICON_SHADER_V, ICON_SHADER_F)?;
        let u_icon_tex = program.get_uniform_location(c"uIconTex")?;
        let u_color = program.get_uniform_location(c"uColor")?;

        let mut vao: GLuint = 0;
        let mut vbo: GLuint = 0;
        let mut textures: [GLuint; IconId::COUNT] = [0; IconId::COUNT];

        unsafe {
            gl::GenVertexArrays(1, &mut vao);
            gl::GenBuffers(1, &mut vbo);
            gl::BindVertexArray(vao);
            gl::BindBuffer(gl::ARRAY_BUFFER, vbo);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                (6 * mem::size_of::<IconVertex>()) as isize,
                ptr::null(),
                gl::STREAM_DRAW,
            );

            let pos_loc = gl::GetAttribLocation(program.id(), c"aPos".as_ptr());
            let pos_attr = if pos_loc >= 0 { pos_loc as GLuint } else { 0 };
            let uv_loc = gl::GetAttribLocation(program.id(), c"aUv".as_ptr());
            let uv_attr = if uv_loc >= 0 { uv_loc as GLuint } else { 1 };

            let stride = mem::size_of::<IconVertex>() as GLsizei;
            gl::VertexAttribPointer(pos_attr, 2, gl::FLOAT, gl::FALSE, stride, ptr::null());
            gl::EnableVertexAttribArray(pos_attr);

            let uv_offset = mem::size_of::<f32>() * 2;
            gl::VertexAttribPointer(
                uv_attr,
                2,
                gl::FLOAT,
                gl::FALSE,
                stride,
                uv_offset as *const _,
            );
            gl::EnableVertexAttribArray(uv_attr);

            gl::BindVertexArray(0);
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);

            gl::GenTextures(textures.len() as GLsizei, textures.as_mut_ptr());
            gl::ActiveTexture(gl::TEXTURE1);
            for &tex in &textures {
                gl::BindTexture(gl::TEXTURE_2D, tex);
                gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as GLint);
                gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as GLint);
                gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as GLint);
                gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as GLint);
            }
            gl::BindTexture(gl::TEXTURE_2D, 0);
            gl::ActiveTexture(gl::TEXTURE0);
        }

        let mut renderer = Self {
            program,
            u_icon_tex,
            u_color,
            vao,
            vbo,
            textures,
            rasterized_size_px: 0,
            is_glsl3,
            dual_source_blending,
        };

        renderer.upload_icons(BASE_ICON_SIZE_PX as u32)?;
        Ok(renderer)
    }

    /// Re-rasterize icon textures when the display scale factor changes.
    pub fn ensure_scale(&mut self, scale_factor: f32) {
        let target_px = (BASE_ICON_SIZE_PX * scale_factor)
            .round()
            .clamp(MIN_ICON_SIZE_PX, MAX_ICON_SIZE_PX) as u32;
        if target_px == self.rasterized_size_px {
            return;
        }

        if let Err(err) = self.upload_icons(target_px) {
            log::error!("Failed to rasterize icons at {target_px}px: {err}");
        }
    }

    fn upload_icons(&mut self, size_px: u32) -> Result<(), Error> {
        let internal_format = if self.is_glsl3 { gl::RGBA8 } else { gl::RGBA } as GLint;

        unsafe {
            gl::PixelStorei(gl::UNPACK_ALIGNMENT, 1);
            gl::ActiveTexture(gl::TEXTURE1);
        }

        for icon in IconId::ALL {
            let pixels = rasterize_svg(icon.svg(), size_px).map_err(Error::Other)?;
            unsafe {
                gl::BindTexture(gl::TEXTURE_2D, self.textures[icon.index()]);
                gl::TexImage2D(
                    gl::TEXTURE_2D,
                    0,
                    internal_format,
                    size_px as GLsizei,
                    size_px as GLsizei,
                    0,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    pixels.as_ptr().cast(),
                );
            }
        }

        unsafe {
            gl::BindTexture(gl::TEXTURE_2D, 0);
            gl::ActiveTexture(gl::TEXTURE0);
        }

        self.rasterized_size_px = size_px;
        Ok(())
    }

    /// Draw a single icon quad in window pixel coordinates `(x, y, width, height)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        icon: IconId,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Rgb,
        alpha: f32,
        size_info: &SizeInfo,
    ) {
        if width <= 0.0 || height <= 0.0 || size_info.width() <= 0.0 || size_info.height() <= 0.0 {
            return;
        }

        let half_width = size_info.width() / 2.0;
        let half_height = size_info.height() / 2.0;
        let ndc_x = x / half_width - 1.0;
        let ndc_y = -y / half_height + 1.0;
        let ndc_w = width / half_width;
        let ndc_h = height / half_height;

        let vertices = [
            IconVertex { x: ndc_x, y: ndc_y, u: 0.0, v: 0.0 },
            IconVertex { x: ndc_x, y: ndc_y - ndc_h, u: 0.0, v: 1.0 },
            IconVertex { x: ndc_x + ndc_w, y: ndc_y, u: 1.0, v: 0.0 },
            IconVertex { x: ndc_x + ndc_w, y: ndc_y, u: 1.0, v: 0.0 },
            IconVertex { x: ndc_x + ndc_w, y: ndc_y - ndc_h, u: 1.0, v: 1.0 },
            IconVertex { x: ndc_x, y: ndc_y - ndc_h, u: 0.0, v: 1.0 },
        ];

        unsafe {
            gl::Viewport(0, 0, size_info.width() as i32, size_info.height() as i32);
            gl::BlendFuncSeparate(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA, gl::SRC_ALPHA, gl::ONE);

            gl::UseProgram(self.program.id());
            gl::ActiveTexture(gl::TEXTURE1);
            gl::BindTexture(gl::TEXTURE_2D, self.textures[icon.index()]);
            gl::Uniform1i(self.u_icon_tex, 1);
            gl::Uniform4f(
                self.u_color,
                f32::from(color.r) / 255.0,
                f32::from(color.g) / 255.0,
                f32::from(color.b) / 255.0,
                alpha.clamp(0.0, 1.0),
            );

            gl::BindVertexArray(self.vao);
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vbo);
            gl::BufferSubData(
                gl::ARRAY_BUFFER,
                0,
                mem::size_of_val(&vertices) as isize,
                vertices.as_ptr().cast(),
            );
            gl::DrawArrays(gl::TRIANGLES, 0, 6);

            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
            gl::BindVertexArray(0);
            gl::BindTexture(gl::TEXTURE_2D, 0);
            gl::ActiveTexture(gl::TEXTURE0);
            gl::UseProgram(0);

            if self.dual_source_blending {
                gl::BlendFunc(gl::SRC1_COLOR, gl::ONE_MINUS_SRC1_COLOR);
            }
        }
    }
}

impl Drop for IconRenderer {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteTextures(self.textures.len() as GLsizei, self.textures.as_ptr());
            gl::DeleteBuffers(1, &self.vbo);
            gl::DeleteVertexArrays(1, &self.vao);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_iconify_svgs_rasterize_at_1x_and_2x_dpi() {
        assert_eq!(IconId::ALL.len(), 13);
        assert_eq!(IconId::COUNT, IconId::ALL.len());
        let textures_slot_check = [0 as GLuint; IconId::COUNT];
        for (expected_index, icon) in IconId::ALL.into_iter().enumerate() {
            assert_eq!(icon.index(), expected_index);
            assert!(icon.index() < textures_slot_check.len());
            for size_px in [16_u32, 32_u32] {
                let pixels = rasterize_svg(icon.svg(), size_px).expect("SVG should rasterize");
                assert_eq!(pixels.len(), (size_px * size_px * 4) as usize);
                let has_alpha = pixels.chunks_exact(4).any(|rgba| rgba[3] > 0);
                assert!(has_alpha, "{icon:?} at {size_px}px should contain non-zero alpha pixels");
            }
        }
    }

    #[test]
    fn rasterize_rejects_zero_size() {
        let result = rasterize_svg(IconId::Terminal.svg(), 0);
        assert!(result.is_err());
    }
}
