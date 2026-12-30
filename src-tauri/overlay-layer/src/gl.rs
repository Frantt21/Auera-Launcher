use std::cell::{Cell, RefCell};
use std::ffi::{c_void, CStr, CString};
use std::num::NonZeroU32;
use std::sync::OnceLock;

use glow::HasContext;

use crate::common::{
    current_panels, layout_panels, log, mark_rendered, record_frame, start_socket_server,
};

type GlxSwapBuffers = unsafe extern "C" fn(*mut c_void, libc::c_ulong);
type EglSwapBuffers = unsafe extern "C" fn(*mut c_void, *mut c_void) -> libc::c_uint;
type GetProcAddress = unsafe extern "C" fn(*const u8) -> *const c_void;

static NEXT_GLX: OnceLock<Option<GlxSwapBuffers>> = OnceLock::new();
static NEXT_EGL: OnceLock<Option<EglSwapBuffers>> = OnceLock::new();

type GetProc = unsafe extern "C" fn(*const u8) -> *const c_void;
static REAL_GLX_GPA: OnceLock<Option<GetProc>> = OnceLock::new();
static REAL_EGL_GPA: OnceLock<Option<GetProc>> = OnceLock::new();

#[cfg(target_env = "gnu")]
type Dlsym = unsafe extern "C" fn(*mut c_void, *const libc::c_char) -> *mut c_void;
#[cfg(target_env = "gnu")]
static REAL_DLSYM: OnceLock<Option<Dlsym>> = OnceLock::new();

#[cfg(target_env = "gnu")]
#[no_mangle]
pub unsafe extern "C" fn dlsym(
    handle: *mut c_void,
    symbol: *const libc::c_char,
) -> *mut c_void {
    if !symbol.is_null() {
        let name = CStr::from_ptr(symbol);
        if name == c"glXSwapBuffers" {
            return glXSwapBuffers as *const () as *mut c_void;
        }
        if name == c"eglSwapBuffers" {
            return eglSwapBuffers as *const () as *mut c_void;
        }
        if name == c"glXGetProcAddress" || name == c"glXGetProcAddressARB" {
            return glXGetProcAddressARB as *const () as *mut c_void;
        }
        if name == c"eglGetProcAddress" {
            return eglGetProcAddress as *const () as *mut c_void;
        }
    }
    match real_dlsym() {
        Some(dlsym) => dlsym(handle, symbol),
        None => std::ptr::null_mut(),
    }
}

#[cfg(target_env = "gnu")]
fn real_dlsym() -> Option<Dlsym> {
    *REAL_DLSYM.get_or_init(|| unsafe {
        let raw = libc::dlvsym(
            libc::RTLD_NEXT,
            c"dlsym".as_ptr(),
            c"GLIBC_2.2.5".as_ptr(),
        );
        (!raw.is_null()).then(|| std::mem::transmute::<*mut c_void, Dlsym>(raw))
    })
}

unsafe fn symbol(handle: *mut c_void, name: &CStr) -> *mut c_void {
    #[cfg(target_env = "gnu")]
    {
        match real_dlsym() {
            Some(dlsym) => dlsym(handle, name.as_ptr()),
            None => std::ptr::null_mut(),
        }
    }
    #[cfg(not(target_env = "gnu"))]
    {
        libc::dlsym(handle, name.as_ptr())
    }
}

#[no_mangle]
pub unsafe extern "C" fn glXGetProcAddressARB(name: *const u8) -> *const c_void {
    glx_get_proc_address(name)
}

#[no_mangle]
pub unsafe extern "C" fn glXGetProcAddress(name: *const u8) -> *const c_void {
    glx_get_proc_address(name)
}

unsafe fn glx_get_proc_address(name: *const u8) -> *const c_void {
    if !name.is_null() {
        let name = CStr::from_ptr(name as *const libc::c_char);
        if name == c"glXSwapBuffers" {
            return glXSwapBuffers as *const () as *const c_void;
        }
    }
    match *REAL_GLX_GPA.get_or_init(|| load_gpa(c"libGL.so.1", c"glXGetProcAddressARB")) {
        Some(get_proc) => get_proc(name),
        None => std::ptr::null(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn eglGetProcAddress(name: *const u8) -> *const c_void {
    if !name.is_null() {
        let name = CStr::from_ptr(name as *const libc::c_char);
        if name == c"eglSwapBuffers" {
            return eglSwapBuffers as *const () as *const c_void;
        }
    }
    match *REAL_EGL_GPA.get_or_init(|| load_gpa(c"libEGL.so.1", c"eglGetProcAddress")) {
        Some(get_proc) => get_proc(name),
        None => std::ptr::null(),
    }
}

unsafe fn load_gpa(library: &CStr, name: &CStr) -> Option<GetProc> {
    let handle = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
    if handle.is_null() {
        return None;
    }
    let mut raw = symbol(handle, name);
    if raw.is_null() && name == c"glXGetProcAddressARB" {
        raw = symbol(handle, c"glXGetProcAddress");
    }
    (!raw.is_null()).then(|| std::mem::transmute::<*mut c_void, GetProc>(raw))
}

thread_local! {
    static GL_STATE: RefCell<Option<GlState>> = const { RefCell::new(None) };
    static GL_FAILED: Cell<bool> = const { Cell::new(false) };
}

struct GlState {
    gl: glow::Context,
    handles: Vec<*mut c_void>,
    program: glow::Program,
    vao: Option<glow::VertexArray>,
    vbo: glow::Buffer,
    textures: [glow::Texture; 2],
    texture_ids: [u64; 2],
    backdrops: [glow::Texture; 2],
    backdrop_sizes: [(i32, i32); 2],
    context: *mut c_void,
    major: u32,
    minor: u32,
}

struct Saved {
    blend: bool,
    depth: bool,
    cull: bool,
    scissor: bool,
    program: i32,
    active_texture: i32,
    texture0: i32,
    texture1: i32,
    array_buffer: i32,
    unpack_buffer: Option<i32>,
    unpack_alignment: i32,
    unpack_row: i32,
    unpack_skip_rows: i32,
    unpack_skip_pixels: i32,
    blend_src_rgb: i32,
    blend_dst_rgb: i32,
    blend_src_alpha: i32,
    blend_dst_alpha: i32,
    blend_eq_rgb: i32,
    blend_eq_alpha: i32,
    color_mask: [i32; 4],
    depth_mask: i32,
    read_framebuffer: Option<i32>,
    framebuffer: Option<i32>,
    framebuffer_srgb: Option<bool>,
    vao: Option<i32>,
    sampler: Option<i32>,
    sampler1: Option<i32>,
    read_buffer: Option<i32>,
}

#[no_mangle]
pub unsafe extern "C" fn glXSwapBuffers(display: *mut c_void, drawable: libc::c_ulong) {
    start_socket_server();
    record_frame("gl");
    if !current_panels().is_empty() {
        draw_toast();
    }
    if let Some(next) = *NEXT_GLX.get_or_init(|| {
        let next = load_next::<GlxSwapBuffers>(c"glXSwapBuffers", c"libGL.so.1");
        if next.is_none() {
            log("gl: no se encontró glXSwapBuffers real");
        }
        next
    }) {
        next(display, drawable);
    }
}

#[no_mangle]
pub unsafe extern "C" fn eglSwapBuffers(
    display: *mut c_void,
    surface: *mut c_void,
) -> libc::c_uint {
    start_socket_server();
    record_frame("gl");
    if !current_panels().is_empty() {
        draw_toast();
    }
    if let Some(next) = *NEXT_EGL.get_or_init(|| {
        let next = load_next::<EglSwapBuffers>(c"eglSwapBuffers", c"libEGL.so.1");
        if next.is_none() {
            log("gl: no se encontró eglSwapBuffers real");
        }
        next
    }) {
        next(display, surface)
    } else {
        0
    }
}

fn draw_toast() {
    if GL_FAILED.with(Cell::get) {
        return;
    }
    GL_STATE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(state) = slot.as_ref() {
            if state.context != unsafe { current_context(&state.handles) } {
                log("gl: contexto cambiado");
                *slot = None;
                GL_FAILED.with(|failed| failed.set(false));
            }
        }
        if slot.is_none() {
            match unsafe { GlState::new() } {
                Ok(state) => *slot = Some(state),
                Err(error) => {
                    log(&format!("gl: {error}"));
                    GL_FAILED.with(|failed| failed.set(true));
                    return;
                }
            }
        }
        if let Some(state) = slot.as_mut() {
            unsafe { state.draw() };
        }
    });
}

impl GlState {
    unsafe fn new() -> Result<Self, String> {
        let mut handles = Vec::new();
        for library in [c"libGL.so.1", c"libEGL.so.1", c"libGLESv2.so.2"] {
            let handle = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if !handle.is_null() {
                handles.push(handle);
            }
        }
        if handles.is_empty() {
            return Err("no se pudo cargar OpenGL".into());
        }
        let gpa = handles.iter().find_map(|handle| {
            let raw = symbol(*handle, c"glXGetProcAddressARB");
            (!raw.is_null()).then(|| std::mem::transmute::<*mut c_void, GetProcAddress>(raw))
        });
        let egpa = handles.iter().find_map(|handle| {
            let raw = symbol(*handle, c"eglGetProcAddress");
            (!raw.is_null()).then(|| std::mem::transmute::<*mut c_void, GetProcAddress>(raw))
        });
        let glx_context = context_from(&handles, c"glXGetCurrentContext");
        let egl_context = context_from(&handles, c"eglGetCurrentContext");
        let prefer_egl = !egl_context.is_null() && glx_context.is_null();
        log(&format!(
            "gl: loader {} (glx={} egl={})",
            if prefer_egl { "EGL" } else { "GLX" },
            !glx_context.is_null(),
            !egl_context.is_null()
        ));
        let loader = |name: &str| {
            let Ok(name) = CString::new(name) else {
                return std::ptr::null();
            };
            let loaders = if prefer_egl { [egpa, gpa] } else { [gpa, egpa] };
            for loader in loaders.into_iter().flatten() {
                let pointer = loader(name.as_ptr() as *const u8);
                if !pointer.is_null() {
                    return pointer;
                }
            }
            for handle in &handles {
                let pointer = symbol(*handle, &name);
                if !pointer.is_null() {
                    return pointer;
                }
            }
            std::ptr::null()
        };
        let gl = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            glow::Context::from_loader_function(loader)
        }))
        .map_err(|_| "contexto OpenGL no válido".to_string())?;
        let version = gl.get_parameter_string(glow::VERSION);
        let major = gl.version().major;
        let minor = gl.version().minor;
        log(&format!("gl: contexto {version}"));
        if gl.version().is_embedded {
            return Err("OpenGL ES no soportado".into());
        }
        let program = build_program(&gl)?;
        let vbo = gl
            .create_buffer()
            .map_err(|error| format!("gl buffer: {error}"))?;
        let texture_a = gl
            .create_texture()
            .map_err(|error| format!("gl textura: {error}"))?;
        let texture_b = gl
            .create_texture()
            .map_err(|error| format!("gl textura: {error}"))?;
        let backdrop_a = gl
            .create_texture()
            .map_err(|error| format!("gl textura: {error}"))?;
        let backdrop_b = gl
            .create_texture()
            .map_err(|error| format!("gl textura: {error}"))?;
        let vertices: [f32; 16] = [
            0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ];
        let bytes: Vec<u8> = vertices.iter().flat_map(|value| value.to_ne_bytes()).collect();
        let previous_buffer = gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING);
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
        gl.bind_buffer(
            glow::ARRAY_BUFFER,
            nz(previous_buffer).map(glow::NativeBuffer),
        );
        let vao = if major >= 3 {
            Some(
                gl.create_vertex_array()
                    .map_err(|error| format!("gl VAO: {error}"))?,
            )
        } else {
            None
        };
        let context = if prefer_egl {
            egl_context
        } else if !glx_context.is_null() {
            glx_context
        } else {
            egl_context
        };
        Ok(Self {
            gl,
            handles,
            program,
            vao,
            vbo,
            textures: [texture_a, texture_b],
            texture_ids: [0, 0],
            backdrops: [backdrop_a, backdrop_b],
            backdrop_sizes: [(0, 0), (0, 0)],
            context,
            major,
            minor,
        })
    }

    unsafe fn draw(&mut self) {
        let gl = &self.gl;
        let mut viewport = [0_i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let panels = layout_panels(
            &current_panels(),
            viewport[2] as f32,
            viewport[3] as f32,
        );
        if panels.is_empty() || viewport[2] <= 0 || viewport[3] <= 0 {
            return;
        }
        let saved = Saved::capture(gl, self.major, self.minor);
        if self.major >= 3 {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if let Some(vao) = self.vao {
                gl.bind_vertex_array(Some(vao));
            }
        }
        let framebuffer_srgb = self.major >= 3 && gl.is_enabled(glow::FRAMEBUFFER_SRGB);
        if framebuffer_srgb {
            gl.disable(glow::FRAMEBUFFER_SRGB);
        }
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::DEPTH_TEST);
        gl.enable(glow::BLEND);
        gl.blend_func_separate(
            glow::SRC_ALPHA,
            glow::ONE_MINUS_SRC_ALPHA,
            glow::ONE,
            glow::ONE_MINUS_SRC_ALPHA,
        );
        gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
        gl.color_mask(true, true, true, true);
        gl.depth_mask(false);

        if saved.unpack_buffer.is_some() {
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.pixel_store_i32(glow::UNPACK_SKIP_ROWS, 0);
        gl.pixel_store_i32(glow::UNPACK_SKIP_PIXELS, 0);

        gl.active_texture(glow::TEXTURE0);
        if self.major > 3 || (self.major == 3 && self.minor >= 3) {
            gl.bind_sampler(0, None);
            gl.bind_sampler(1, None);
        }
        if self.major >= 3 {
            gl.read_buffer(glow::BACK);
        }

        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 16, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, 16, 8);

        gl.use_program(Some(self.program));
        let viewport_location = gl.get_uniform_location(self.program, "u_viewport");
        let origin_location = gl.get_uniform_location(self.program, "u_origin");
        let size_location = gl.get_uniform_location(self.program, "u_size");
        let texture_location = gl.get_uniform_location(self.program, "u_texture");
        let backdrop_location = gl.get_uniform_location(self.program, "u_backdrop");
        let backdrop_size_location = gl.get_uniform_location(self.program, "u_backdrop_size");
        let margin_location = gl.get_uniform_location(self.program, "u_margin");
        let radius_location = gl.get_uniform_location(self.program, "u_radius");
        let blur_location = gl.get_uniform_location(self.program, "u_blur");
        let opacity_location = gl.get_uniform_location(self.program, "u_opacity");
        gl.uniform_2_f32_slice(viewport_location.as_ref(), &[viewport[2] as f32, viewport[3] as f32]);
        gl.uniform_1_i32(texture_location.as_ref(), 0);
        gl.uniform_1_i32(backdrop_location.as_ref(), 1);

        if self.major > 3 || (self.major == 3 && self.minor >= 3) {
            gl.bind_sampler(1, None);
        }
        gl.active_texture(glow::TEXTURE1);
        for panel in &panels {
            let toast = &panel.toast;
            if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                continue;
            }
            if !toast.blur || toast.radius <= 0.0 {
                continue;
            }
            let slot = toast.slot.min(1);
            let margin = toast.radius.ceil() as i32;
            let width = toast.width as i32 + margin * 2;
            let height = toast.height as i32 + margin * 2;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.backdrops[slot]));
            if self.backdrop_sizes[slot] != (width, height) {
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    width,
                    height,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                self.backdrop_sizes[slot] = (width, height);
            }
            let src_x = panel.x.round() as i32 - margin;
            let src_y_top = panel.y.round() as i32 - margin;
            let src_y = viewport[3] - (src_y_top + height);
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, src_x, src_y, width, height);
        }
        gl.active_texture(glow::TEXTURE0);

        for panel in &panels {
            let toast = &panel.toast;
            if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                continue;
            }
            let slot = toast.slot.min(1);
            let blur = toast.blur && toast.radius > 0.0;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[slot]));
            if self.texture_ids[slot] != toast.id {
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    toast.width as i32,
                    toast.height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(toast.data.as_slice())),
                );
                self.texture_ids[slot] = toast.id;
            }
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(
                glow::TEXTURE_2D,
                Some(if blur {
                    self.backdrops[slot]
                } else {
                    self.textures[slot]
                }),
            );
            gl.active_texture(glow::TEXTURE0);
            let (backdrop_size, margin, radius) = if blur {
                let margin = toast.radius.ceil();
                (
                    [
                        toast.width as f32 + margin * 2.0,
                        toast.height as f32 + margin * 2.0,
                    ],
                    margin,
                    toast.radius,
                )
            } else {
                ([1.0, 1.0], 0.0, 0.0)
            };
            gl.uniform_2_f32_slice(
                origin_location.as_ref(),
                &[panel.x, panel.y],
            );
            gl.uniform_2_f32_slice(
                size_location.as_ref(),
                &[toast.width as f32, toast.height as f32],
            );
            gl.uniform_2_f32_slice(backdrop_size_location.as_ref(), &backdrop_size);
            gl.uniform_1_f32(margin_location.as_ref(), margin);
            gl.uniform_1_f32(radius_location.as_ref(), radius);
            gl.uniform_1_f32(blur_location.as_ref(), if blur { 1.0 } else { 0.0 });
            gl.uniform_1_f32(opacity_location.as_ref(), panel.opacity);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            mark_rendered(toast.id);
        }
        saved.restore(gl);
        if framebuffer_srgb {
            gl.enable(glow::FRAMEBUFFER_SRGB);
        }
    }
}

impl Saved {
    unsafe fn capture(gl: &glow::Context, major: u32, minor: u32) -> Self {
        let mut color_mask = [0_i32; 4];
        gl.get_parameter_i32_slice(glow::COLOR_WRITEMASK, &mut color_mask);
        let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
        gl.active_texture(glow::TEXTURE0);
        let texture0 = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
        let sampler = (major > 3 || (major == 3 && minor >= 3))
            .then(|| gl.get_parameter_i32(glow::SAMPLER_BINDING));
        gl.active_texture(glow::TEXTURE1);
        let texture1 = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
        let sampler1 = (major > 3 || (major == 3 && minor >= 3))
            .then(|| gl.get_parameter_i32(glow::SAMPLER_BINDING));
        gl.active_texture(active_texture as u32);
        Self {
            blend: gl.is_enabled(glow::BLEND),
            depth: gl.is_enabled(glow::DEPTH_TEST),
            cull: gl.is_enabled(glow::CULL_FACE),
            scissor: gl.is_enabled(glow::SCISSOR_TEST),
            program: gl.get_parameter_i32(glow::CURRENT_PROGRAM),
            active_texture,
            texture0,
            texture1,
            array_buffer: gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING),
            unpack_buffer: (major > 2 || (major == 2 && minor >= 1))
                .then(|| gl.get_parameter_i32(glow::PIXEL_UNPACK_BUFFER_BINDING)),
            unpack_alignment: gl.get_parameter_i32(glow::UNPACK_ALIGNMENT),
            unpack_row: gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH),
            unpack_skip_rows: gl.get_parameter_i32(glow::UNPACK_SKIP_ROWS),
            unpack_skip_pixels: gl.get_parameter_i32(glow::UNPACK_SKIP_PIXELS),
            blend_src_rgb: gl.get_parameter_i32(glow::BLEND_SRC_RGB),
            blend_dst_rgb: gl.get_parameter_i32(glow::BLEND_DST_RGB),
            blend_src_alpha: gl.get_parameter_i32(glow::BLEND_SRC_ALPHA),
            blend_dst_alpha: gl.get_parameter_i32(glow::BLEND_DST_ALPHA),
            blend_eq_rgb: gl.get_parameter_i32(glow::BLEND_EQUATION_RGB),
            blend_eq_alpha: gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA),
            color_mask,
            depth_mask: gl.get_parameter_i32(glow::DEPTH_WRITEMASK),
            read_framebuffer: (major >= 3).then(|| gl.get_parameter_i32(glow::READ_FRAMEBUFFER_BINDING)),
            framebuffer: (major >= 3).then(|| gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING)),
            framebuffer_srgb: (major >= 3).then(|| gl.is_enabled(glow::FRAMEBUFFER_SRGB)),
            vao: (major >= 3).then(|| gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING)),
            sampler,
            sampler1,
            read_buffer: (major >= 3).then(|| gl.get_parameter_i32(glow::READ_BUFFER)),
        }
    }

    unsafe fn restore(self, gl: &glow::Context) {
        gl.color_mask(
            self.color_mask[0] != 0,
            self.color_mask[1] != 0,
            self.color_mask[2] != 0,
            self.color_mask[3] != 0,
        );
        gl.depth_mask(self.depth_mask != 0);
        gl.blend_func_separate(
            self.blend_src_rgb as u32,
            self.blend_dst_rgb as u32,
            self.blend_src_alpha as u32,
            self.blend_dst_alpha as u32,
        );
        gl.blend_equation_separate(self.blend_eq_rgb as u32, self.blend_eq_alpha as u32);
        toggle(gl, glow::BLEND, self.blend);
        toggle(gl, glow::DEPTH_TEST, self.depth);
        toggle(gl, glow::CULL_FACE, self.cull);
        toggle(gl, glow::SCISSOR_TEST, self.scissor);
        gl.use_program(nz(self.program).map(glow::NativeProgram));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, nz(self.texture0).map(glow::NativeTexture));
        if let Some(sampler) = self.sampler {
            gl.bind_sampler(0, nz(sampler).map(glow::NativeSampler));
        }
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, nz(self.texture1).map(glow::NativeTexture));
        if let Some(sampler) = self.sampler1 {
            gl.bind_sampler(1, nz(sampler).map(glow::NativeSampler));
        }
        gl.active_texture(self.active_texture as u32);
        gl.bind_buffer(glow::ARRAY_BUFFER, nz(self.array_buffer).map(glow::NativeBuffer));
        if let Some(unpack_buffer) = self.unpack_buffer {
            gl.bind_buffer(
                glow::PIXEL_UNPACK_BUFFER,
                nz(unpack_buffer).map(glow::NativeBuffer),
            );
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, self.unpack_alignment);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, self.unpack_row);
        gl.pixel_store_i32(glow::UNPACK_SKIP_ROWS, self.unpack_skip_rows);
        gl.pixel_store_i32(glow::UNPACK_SKIP_PIXELS, self.unpack_skip_pixels);
        if let Some(vao) = self.vao {
            gl.bind_vertex_array(nz(vao).map(glow::NativeVertexArray));
        }
        if let Some(framebuffer) = self.framebuffer {
            gl.bind_framebuffer(
                glow::DRAW_FRAMEBUFFER,
                nz(framebuffer).map(glow::NativeFramebuffer),
            );
        }
        if let Some(framebuffer) = self.read_framebuffer {
            gl.bind_framebuffer(
                glow::READ_FRAMEBUFFER,
                nz(framebuffer).map(glow::NativeFramebuffer),
            );
        }
        if let Some(read_buffer) = self.read_buffer {
            gl.read_buffer(read_buffer as u32);
        }
        if let Some(srgb) = self.framebuffer_srgb {
            toggle(gl, glow::FRAMEBUFFER_SRGB, srgb);
        }
    }
}

unsafe fn toggle(gl: &glow::Context, state: u32, enabled: bool) {
    if enabled {
        gl.enable(state);
    } else {
        gl.disable(state);
    }
}

fn nz(raw: i32) -> Option<NonZeroU32> {
    NonZeroU32::new(raw as u32)
}

unsafe fn load_next<T: Copy>(name: &CStr, library: &CStr) -> Option<T> {
    let mut raw = symbol(libc::RTLD_NEXT, name);
    if raw.is_null() {
        // El juego puede cargar libGL/libEGL con dlopen(RTLD_LOCAL), fuera del
        // ámbito global que busca RTLD_NEXT. Resolver desde la biblioteca real.
        let handle = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if !handle.is_null() {
            raw = symbol(handle, name);
        }
    }
    if raw.is_null() {
        return None;
    }
    Some(std::mem::transmute_copy::<*mut c_void, T>(&raw))
}

unsafe fn context_from(handles: &[*mut c_void], name: &CStr) -> *mut c_void {
    for handle in handles {
        let raw = symbol(*handle, name);
        if raw.is_null() {
            continue;
        }
        let get_context =
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(raw);
        let context = get_context();
        if !context.is_null() {
            return context;
        }
    }
    std::ptr::null_mut()
}

unsafe fn current_context(handles: &[*mut c_void]) -> *mut c_void {
    for (library, name) in [
        (c"libGL.so.1", c"glXGetCurrentContext"),
        (c"libEGL.so.1", c"eglGetCurrentContext"),
    ] {
        let handle = handles
            .iter()
            .copied()
            .find(|handle| {
                let probe = symbol(*handle, name);
                !probe.is_null()
            })
            .or_else(|| {
                let opened = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
                (!opened.is_null()).then_some(opened)
            });
        let Some(handle) = handle else {
            continue;
        };
        let raw = symbol(handle, name);
        if raw.is_null() {
            continue;
        }
        let get_context = std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(raw);
        let context = get_context();
        if !context.is_null() {
            return context;
        }
    }
    std::ptr::null_mut()
}

unsafe fn build_program(gl: &glow::Context) -> Result<glow::Program, String> {
    let versions = [
        (VERTEX_120, FRAGMENT_120),
        (VERTEX_330, FRAGMENT_330),
    ];
    for (vertex, fragment) in versions {
        let program = gl
            .create_program()
            .map_err(|error| format!("gl programa: {error}"))?;
        let vertex_shader = match compile(gl, glow::VERTEX_SHADER, vertex) {
            Ok(shader) => shader,
            Err(error) => {
                gl.delete_program(program);
                log(&format!("gl: vertex {error}"));
                continue;
            }
        };
        let fragment_shader = match compile(gl, glow::FRAGMENT_SHADER, fragment) {
            Ok(shader) => shader,
            Err(error) => {
                gl.delete_shader(vertex_shader);
                gl.delete_program(program);
                log(&format!("gl: fragment {error}"));
                continue;
            }
        };
        gl.attach_shader(program, vertex_shader);
        gl.attach_shader(program, fragment_shader);
        gl.bind_attrib_location(program, 0, "a_pos");
        gl.bind_attrib_location(program, 1, "a_uv");
        gl.link_program(program);
        gl.delete_shader(vertex_shader);
        gl.delete_shader(fragment_shader);
        if gl.get_program_link_status(program) {
            return Ok(program);
        }
        log(&format!("gl: link {}", gl.get_program_info_log(program)));
        gl.delete_program(program);
    }
    Err("GLSL no compatible".into())
}

unsafe fn compile(gl: &glow::Context, kind: u32, source: &str) -> Result<glow::Shader, String> {
    let shader = gl
        .create_shader(kind)
        .map_err(|error| format!("gl shader: {error}"))?;
    gl.shader_source(shader, source);
    gl.compile_shader(shader);
    if gl.get_shader_compile_status(shader) {
        Ok(shader)
    } else {
        let log = gl.get_shader_info_log(shader);
        gl.delete_shader(shader);
        Err(log)
    }
}

const VERTEX_120: &str = r#"#version 120
attribute vec2 a_pos;
attribute vec2 a_uv;
uniform vec2 u_viewport;
uniform vec2 u_origin;
uniform vec2 u_size;
varying vec2 v_uv;
varying vec2 v_local;
varying vec2 v_panel_size;
void main() {
    vec2 p = u_origin + a_pos * u_size;
    vec2 ndc = vec2(p.x / u_viewport.x * 2.0 - 1.0, 1.0 - p.y / u_viewport.y * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_uv = a_uv;
    v_local = a_pos * u_size;
    v_panel_size = u_size;
}
"#;

const FRAGMENT_120: &str = r#"#version 120
uniform sampler2D u_texture;
uniform sampler2D u_backdrop;
uniform vec2 u_backdrop_size;
uniform float u_margin;
uniform float u_radius;
uniform float u_blur;
uniform float u_opacity;
varying vec2 v_uv;
varying vec2 v_local;
varying vec2 v_panel_size;

float rounded_distance(vec2 point, vec2 size, float radius) {
    vec2 half_size = size * 0.5;
    vec2 q = abs(point - half_size) - (half_size - vec2(radius));
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    vec4 toast = texture2D(u_texture, v_uv);
    if (u_blur > 0.5) {
        vec2 backdrop_uv = vec2(
            (v_local.x + u_margin) / u_backdrop_size.x,
            1.0 - (v_local.y + u_margin) / u_backdrop_size.y
        );
        vec2 step_uv = vec2(1.0 / u_backdrop_size.x, 1.0 / u_backdrop_size.y);
        float spacing = max(u_radius, 1.0) * 0.5;
        vec3 sum = vec3(0.0);
        float weights = 0.0;
        for (int y = -2; y <= 2; y++) {
            for (int x = -2; x <= 2; x++) {
                float weight = exp(-0.5 * float(x * x + y * y));
                vec2 offset = vec2(float(x), float(y)) * spacing * step_uv;
                sum += texture2D(u_backdrop, backdrop_uv + offset).rgb * weight;
                weights += weight;
            }
        }
        vec3 backdrop = sum / weights;
        backdrop *= 0.592;
        float distance = rounded_distance(v_local, v_panel_size, u_radius);
        float mask = 1.0 - smoothstep(-0.75, 0.75, distance);
        gl_FragColor = vec4(mix(backdrop, toast.rgb, toast.a), mask * u_opacity);
        return;
    }
    gl_FragColor = vec4(toast.rgb, toast.a * u_opacity);
}
"#;

const VERTEX_330: &str = r#"#version 330 core
in vec2 a_pos;
in vec2 a_uv;
uniform vec2 u_viewport;
uniform vec2 u_origin;
uniform vec2 u_size;
out vec2 v_uv;
out vec2 v_local;
out vec2 v_panel_size;
void main() {
    vec2 p = u_origin + a_pos * u_size;
    vec2 ndc = vec2(p.x / u_viewport.x * 2.0 - 1.0, 1.0 - p.y / u_viewport.y * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_uv = a_uv;
    v_local = a_pos * u_size;
    v_panel_size = u_size;
}
"#;

const FRAGMENT_330: &str = r#"#version 330 core
uniform sampler2D u_texture;
uniform sampler2D u_backdrop;
uniform vec2 u_backdrop_size;
uniform float u_margin;
uniform float u_radius;
uniform float u_blur;
uniform float u_opacity;
in vec2 v_uv;
in vec2 v_local;
in vec2 v_panel_size;
out vec4 frag_color;

float rounded_distance(vec2 point, vec2 size, float radius) {
    vec2 half_size = size * 0.5;
    vec2 q = abs(point - half_size) - (half_size - vec2(radius));
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    vec4 toast = texture(u_texture, v_uv);
    if (u_blur > 0.5) {
        vec2 backdrop_uv = vec2(
            (v_local.x + u_margin) / u_backdrop_size.x,
            1.0 - (v_local.y + u_margin) / u_backdrop_size.y
        );
        vec2 step_uv = vec2(1.0 / u_backdrop_size.x, 1.0 / u_backdrop_size.y);
        float spacing = max(u_radius, 1.0) * 0.5;
        vec3 sum = vec3(0.0);
        float weights = 0.0;
        for (int y = -2; y <= 2; y++) {
            for (int x = -2; x <= 2; x++) {
                float weight = exp(-0.5 * float(x * x + y * y));
                vec2 offset = vec2(float(x), float(y)) * spacing * step_uv;
                sum += texture(u_backdrop, backdrop_uv + offset).rgb * weight;
                weights += weight;
            }
        }
        vec3 backdrop = sum / weights;
        backdrop *= 0.592;
        float distance = rounded_distance(v_local, v_panel_size, u_radius);
        float mask = 1.0 - smoothstep(-0.75, 0.75, distance);
        frag_color = vec4(mix(backdrop, toast.rgb, toast.a), mask * u_opacity);
        return;
    }
    frag_color = vec4(toast.rgb, toast.a * u_opacity);
}
"#;
