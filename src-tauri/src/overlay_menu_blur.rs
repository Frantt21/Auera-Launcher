#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct BlurRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[cfg(target_os = "linux")]
pub fn apply(app: &tauri::AppHandle, region: Option<BlurRegion>) {
    if let Err(error) = linux::apply(app, region) {
        let _ = error;
    }
}

#[cfg(not(target_os = "linux"))]
pub fn apply(_app: &tauri::AppHandle, _region: Option<BlurRegion>) {}

#[cfg(target_os = "linux")]
pub fn reset(app: &tauri::AppHandle) {
    linux::reset(app);
}

#[cfg(not(target_os = "linux"))]
pub fn reset(_app: &tauri::AppHandle) {}

#[cfg(target_os = "linux")]
mod linux {
    use super::BlurRegion;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::ptr;
    use std::sync::Mutex;
    use tauri::Manager;

    use gtk::gdk::prelude::*;
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;

    #[repr(C)]
    struct WlInterface {
        name: *const c_char,
        version: c_int,
        method_count: c_int,
        methods: *const WlMessage,
        event_count: c_int,
        events: *const WlMessage,
    }

    #[repr(C)]
    struct WlMessage {
        name: *const c_char,
        signature: *const c_char,
        types: *const *const WlInterface,
    }

    #[repr(C)]
    struct RegistryListener {
        global: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *const c_char, u32),
        global_remove: unsafe extern "C" fn(*mut c_void, *mut c_void, u32),
    }

    #[repr(C)]
    struct ManagerListener {
        capabilities: unsafe extern "C" fn(*mut c_void, *mut c_void, u32),
    }

    #[link(name = "wayland-client")]
    extern "C" {
        fn wl_proxy_marshal_flags(
            proxy: *mut c_void,
            opcode: u32,
            interface: *const WlInterface,
            version: u32,
            flags: u32,
            ...
        ) -> *mut c_void;
        fn wl_proxy_add_listener(
            proxy: *mut c_void,
            implementation: *mut c_void,
            data: *mut c_void,
        ) -> c_int;
        fn wl_proxy_destroy(proxy: *mut c_void);
        fn wl_display_roundtrip(display: *mut c_void) -> c_int;
        fn wl_display_flush(display: *mut c_void) -> c_int;
        static wl_registry_interface: WlInterface;
        static wl_compositor_interface: WlInterface;
        static wl_region_interface: WlInterface;
        static wl_surface_interface: WlInterface;
    }

    #[link(name = "gdk-3")]
    extern "C" {
        fn gdk_wayland_display_get_wl_display(display: *mut c_void) -> *mut c_void;
        fn gdk_wayland_window_get_wl_surface(window: *mut c_void) -> *mut c_void;
    }

    struct Globals {
        manager: u32,
        compositor: u32,
    }

    struct BlurState {
        display: usize,
        surface: usize,
        registry: usize,
        manager: usize,
        compositor: usize,
        effect: usize,
    }

    static STATE: Mutex<Option<BlurState>> = Mutex::new(None);

    static MANAGER_LISTENER: ManagerListener = ManagerListener {
        capabilities: manager_capabilities,
    };

    unsafe extern "C" fn manager_capabilities(
        _data: *mut c_void,
        _manager: *mut c_void,
        _flags: u32,
    ) {
    }

    unsafe extern "C" fn registry_global(
        data: *mut c_void,
        _registry: *mut c_void,
        name: u32,
        interface: *const c_char,
        _version: u32,
    ) {
        if data.is_null() || interface.is_null() {
            return;
        }
        let globals = &mut *(data as *mut Globals);
        let Ok(name_str) = CStr::from_ptr(interface).to_str() else {
            return;
        };
        match name_str {
            "ext_background_effect_manager_v1" if globals.manager == 0 => globals.manager = name,
            "wl_compositor" if globals.compositor == 0 => globals.compositor = name,
            _ => {}
        }
    }

    unsafe extern "C" fn registry_remove(
        _data: *mut c_void,
        _registry: *mut c_void,
        _name: u32,
    ) {
    }

    unsafe fn leak_types(types: &[*const WlInterface]) -> *const *const WlInterface {
        if types.is_empty() {
            return ptr::null();
        }
        Box::into_raw(types.to_vec().into_boxed_slice()) as *const *const WlInterface
    }

    unsafe fn leak_interface(
        name: &'static CStr,
        methods: Vec<WlMessage>,
        events: Vec<WlMessage>,
    ) -> *const WlInterface {
        let method_count = methods.len() as c_int;
        let event_count = events.len() as c_int;
        let methods = if methods.is_empty() {
            ptr::null()
        } else {
            Box::into_raw(methods.into_boxed_slice()) as *const WlMessage
        };
        let events = if events.is_empty() {
            ptr::null()
        } else {
            Box::into_raw(events.into_boxed_slice()) as *const WlMessage
        };
        Box::into_raw(Box::new(WlInterface {
            name: name.as_ptr(),
            version: 1,
            method_count,
            methods,
            event_count,
            events,
        }))
    }

    unsafe fn protocols() -> (*const WlInterface, *const WlInterface) {
        let effect = leak_interface(
            c"ext_background_effect_surface_v1",
            vec![
                WlMessage {
                    name: c"destroy".as_ptr(),
                    signature: c"".as_ptr(),
                    types: leak_types(&[ptr::null()]),
                },
                WlMessage {
                    name: c"set_blur_region".as_ptr(),
                    signature: c"?o".as_ptr(),
                    types: leak_types(&[&wl_region_interface]),
                },
            ],
            Vec::new(),
        );
        let manager = leak_interface(
            c"ext_background_effect_manager_v1",
            vec![
                WlMessage {
                    name: c"destroy".as_ptr(),
                    signature: c"".as_ptr(),
                    types: leak_types(&[ptr::null()]),
                },
                WlMessage {
                    name: c"get_background_effect".as_ptr(),
                    signature: c"no".as_ptr(),
                    types: leak_types(&[effect, &wl_surface_interface]),
                },
            ],
            vec![WlMessage {
                name: c"capabilities".as_ptr(),
                signature: c"u".as_ptr(),
                types: leak_types(&[ptr::null()]),
            }],
        );
        (manager, effect)
    }

    unsafe fn discover(display: *mut c_void) -> Result<(*mut c_void, u32, u32), String> {
        let registry = wl_proxy_marshal_flags(
            display,
            1,
            &wl_registry_interface,
            1,
            0,
            ptr::null_mut::<c_void>(),
        );
        if registry.is_null() {
            return Err("no se pudo crear el registro Wayland".into());
        }
        let mut globals = Box::new(Globals {
            manager: 0,
            compositor: 0,
        });
        let listener = RegistryListener {
            global: registry_global,
            global_remove: registry_remove,
        };
        if wl_proxy_add_listener(
            registry,
            &listener as *const RegistryListener as *mut c_void,
            &mut *globals as *mut Globals as *mut c_void,
        ) != 0
        {
            wl_proxy_destroy(registry);
            return Err("no se pudo escuchar el registro Wayland".into());
        }
        let result = wl_display_roundtrip(display);
        if result < 0 {
            wl_proxy_destroy(registry);
            return Err("roundtrip Wayland falló".into());
        }
        let manager = globals.manager;
        let compositor = globals.compositor;
        let _ = Box::leak(globals);
        Ok((registry, manager, compositor))
    }

    unsafe fn bind(
        registry: *mut c_void,
        name: u32,
        interface: *const WlInterface,
        version: u32,
    ) -> *mut c_void {
        wl_proxy_marshal_flags(
            registry,
            0,
            interface,
            version,
            0,
            name,
            (*interface).name,
            version,
            ptr::null_mut::<c_void>(),
        )
    }

    fn rect_to_region(region: BlurRegion) -> Option<(i32, i32, i32, i32)> {
        if !region.x.is_finite()
            || !region.y.is_finite()
            || !region.width.is_finite()
            || !region.height.is_finite()
        {
            return None;
        }
        let left = region.x.floor().max(0.0) as i32;
        let top = region.y.floor().max(0.0) as i32;
        let right = (region.x + region.width).ceil().max(0.0) as i32;
        let bottom = (region.y + region.height).ceil().max(0.0) as i32;
        let width = (right - left).max(0);
        let height = (bottom - top).max(0);
        (width > 0 && height > 0).then_some((left, top, width, height))
    }

    unsafe fn set_region(
        compositor: *mut c_void,
        effect: *mut c_void,
        region: Option<(i32, i32, i32, i32)>,
    ) {
        let wl_region = if let Some((x, y, width, height)) = region {
            let wl_region = wl_proxy_marshal_flags(
                compositor,
                1,
                &wl_region_interface,
                1,
                0,
                ptr::null_mut::<c_void>(),
            );
            if wl_region.is_null() {
                return;
            }
            wl_proxy_marshal_flags(
                wl_region,
                1,
                ptr::null(),
                1,
                0,
                x,
                y,
                width,
                height,
            );
            wl_region
        } else {
            ptr::null_mut()
        };
        wl_proxy_marshal_flags(effect, 1, ptr::null(), 1, 0, wl_region);
        if !wl_region.is_null() {
            wl_proxy_marshal_flags(wl_region, 0, ptr::null(), 1, 1);
        }
    }

    unsafe fn destroy_effect(state: &mut BlurState, send_request: bool) {
        if state.effect == 0 {
            return;
        }
        if send_request {
            wl_proxy_marshal_flags(
                state.effect as *mut c_void,
                0,
                ptr::null(),
                1,
                1,
            );
        } else {
            wl_proxy_destroy(state.effect as *mut c_void);
        }
        state.effect = 0;
    }

    fn reset_state(allow_request: bool, current_surface: usize) {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        if state.effect == 0 {
            return;
        }
        let send_request = allow_request
            && current_surface != 0
            && state.surface == current_surface;
        unsafe {
            destroy_effect(state, send_request);
            if send_request {
                wl_display_flush(state.display as *mut c_void);
            }
        }
    }

    fn current_surface(window: &tauri::WebviewWindow) -> *mut c_void {
        let Ok(gtk_window) = window.gtk_window() else {
            return ptr::null_mut();
        };
        let Some(gdk_window) = gtk_window.window() else {
            return ptr::null_mut();
        };
        let display = gdk_window.display();
        if !display.backend().is_wayland() {
            return ptr::null_mut();
        }
        let window_ptr: *mut gtk::gdk::ffi::GdkWindow = gdk_window.to_glib_none().0;
        unsafe {
            gdk_wayland_window_get_wl_surface(window_ptr as *mut c_void)
        }
    }

    pub fn reset(app: &tauri::AppHandle) {
        let Some(window) = app.get_webview_window("overlay-menu") else {
            return;
        };
        if !window.is_visible().unwrap_or(false) {
            reset_state(false, 0);
            return;
        }
        let surface = current_surface(&window) as usize;
        reset_state(true, surface);
    }

    pub fn apply(app: &tauri::AppHandle, region: Option<BlurRegion>) -> Result<(), String> {
        let Some(window) = app.get_webview_window("overlay-menu") else {
            return Ok(());
        };
        let visible = window.is_visible().unwrap_or(false);
        if !visible {
            reset_state(false, 0);
            return Ok(());
        }
        let gtk_window = window.gtk_window().map_err(|error| error.to_string())?;
        let gdk_window = gtk_window
            .window()
            .ok_or_else(|| "ventana sin superficie GDK".to_string())?;
        let display = gdk_window.display();
        if !display.backend().is_wayland() {
            return Ok(());
        }
        let display_ptr: *mut gtk::gdk::ffi::GdkDisplay = display.to_glib_none().0;
        let window_ptr: *mut gtk::gdk::ffi::GdkWindow = gdk_window.to_glib_none().0;
        let display_ptr = display_ptr as *mut c_void;
        let window_ptr = window_ptr as *mut c_void;
        let wl_display = unsafe { gdk_wayland_display_get_wl_display(display_ptr) };
        let wl_surface = unsafe { gdk_wayland_window_get_wl_surface(window_ptr) };
        if wl_display.is_null() || wl_surface.is_null() {
            reset_state(false, 0);
            return Ok(());
        }
        let Some(rect) = region.and_then(rect_to_region) else {
            reset_state(true, wl_surface as usize);
            gtk_window.queue_draw();
            return Ok(());
        };

        let mut guard = STATE.lock().map_err(|_| "blur bloqueado".to_string())?;
        let needs_discovery = guard
            .as_ref()
            .map(|state| state.manager == 0 || state.compositor == 0 || state.display != wl_display as usize)
            .unwrap_or(true);
        if needs_discovery {
            if let Some(state) = guard.take() {
                unsafe {
                    if state.effect != 0 {
                        wl_proxy_destroy(state.effect as *mut c_void);
                    }
                    if state.manager != 0 {
                        wl_proxy_destroy(state.manager as *mut c_void);
                    }
                    if state.compositor != 0 {
                        wl_proxy_destroy(state.compositor as *mut c_void);
                    }
                    if state.registry != 0 {
                        wl_proxy_destroy(state.registry as *mut c_void);
                    }
                }
            }
            let (registry, manager_name, compositor_name) = unsafe { discover(wl_display)? };
            if manager_name == 0 || compositor_name == 0 {
                unsafe { wl_proxy_destroy(registry) };
                return Ok(());
            }
            let (manager_interface, _effect_interface) = unsafe { protocols() };
            let manager = unsafe { bind(registry, manager_name, manager_interface, 1) };
            let compositor = unsafe {
                bind(
                    registry,
                    compositor_name,
                    &wl_compositor_interface,
                    1,
                )
            };
            if manager.is_null() || compositor.is_null() {
                unsafe {
                    if !manager.is_null() {
                        wl_proxy_destroy(manager);
                    }
                    if !compositor.is_null() {
                        wl_proxy_destroy(compositor);
                    }
                    wl_proxy_destroy(registry);
                }
                return Ok(());
            }
            unsafe {
                wl_proxy_add_listener(
                    manager,
                    &MANAGER_LISTENER as *const ManagerListener as *mut c_void,
                    ptr::null_mut(),
                );
            }
            *guard = Some(BlurState {
                display: wl_display as usize,
                surface: wl_surface as usize,
                registry: registry as usize,
                manager: manager as usize,
                compositor: compositor as usize,
                effect: 0,
            });
        }

        let state = guard.as_mut().ok_or_else(|| "blur sin estado".to_string())?;
        if state.effect != 0 && state.surface != wl_surface as usize {
            unsafe {
                destroy_effect(state, false);
            }
        }
        if state.effect == 0 {
            let (_manager_interface, effect_interface) = unsafe { protocols() };
            let effect = unsafe {
                wl_proxy_marshal_flags(
                    state.manager as *mut c_void,
                    1,
                    effect_interface,
                    1,
                    0,
                    ptr::null_mut::<c_void>(),
                    wl_surface,
                )
            };
            if effect.is_null() {
                return Ok(());
            }
            state.effect = effect as usize;
            state.surface = wl_surface as usize;
        }
        unsafe {
            set_region(
                state.compositor as *mut c_void,
                state.effect as *mut c_void,
                Some(rect),
            );
            wl_display_flush(wl_display);
        }
        gtk_window.queue_draw();
        Ok(())
    }
}
