#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::{w, Interface, BOOL, HRESULT};
use windows::Win32::Foundation::{HINSTANCE, HMODULE, TRUE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDeviceAndSwapChain, D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_DESC, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGISwapChain, IDXGISwapChain1, IDXGISwapChain2, IDXGISwapChain3,
    IDXGISwapChain4, DXGI_PRESENT, DXGI_PRESENT_PARAMETERS, DXGI_SWAP_CHAIN_DESC,
    DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_POPUP, WINDOW_EX_STYLE,
};

#[path = "../../overlay-layer/src/common.rs"]
mod common;
mod render;

use common::{current_panels, log, mark_rendered, record_frame, start_socket_server};
use render::{extract_device, DxRenderer};

type PresentFn = unsafe extern "system" fn(*mut c_void, u32, DXGI_PRESENT) -> HRESULT;
type Present1Fn = unsafe extern "system" fn(
    *mut c_void,
    u32,
    DXGI_PRESENT,
    *const DXGI_PRESENT_PARAMETERS,
) -> HRESULT;

const PRESENT_SLOT: usize = 8;
const PRESENT1_SLOT: usize = 22;

static PRESENT_TABLE: OnceLock<Vec<(usize, usize)>> = OnceLock::new();
static PRESENT1_TABLE: OnceLock<Vec<(usize, usize)>> = OnceLock::new();
static RENDERER: OnceLock<Mutex<Option<DxRenderer>>> = OnceLock::new();
static FAILED: AtomicBool = AtomicBool::new(false);
static FAILURES: AtomicU32 = AtomicU32::new(0);
static LAST_ERROR_ID: AtomicU64 = AtomicU64::new(0);
static LAST_DRAW_ID: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

fn renderer_slot() -> &'static Mutex<Option<DxRenderer>> {
    RENDERER.get_or_init(|| Mutex::new(None))
}

fn original_present(this: *mut c_void) -> Option<PresentFn> {
    let vtable = unsafe { *(this as *const usize) };
    let table = PRESENT_TABLE.get()?;
    let address = table
        .iter()
        .find(|(known, _)| *known == vtable)
        .or_else(|| table.first())?
        .1;
    Some(unsafe { std::mem::transmute::<usize, PresentFn>(address) })
}

fn original_present1(this: *mut c_void) -> Option<Present1Fn> {
    let vtable = unsafe { *(this as *const usize) };
    let table = PRESENT1_TABLE.get()?;
    let address = table
        .iter()
        .find(|(known, _)| *known == vtable)
        .or_else(|| table.first())?
        .1;
    Some(unsafe { std::mem::transmute::<usize, Present1Fn>(address) })
}

unsafe fn inspect_vtable<T: Interface>(value: &T, has_present1: bool, out: &mut Vec<(usize, bool)>) {
    let vtable = *(Interface::as_raw(value) as *const usize);
    if let Some(entry) = out.iter_mut().find(|(known, _)| *known == vtable) {
        entry.1 |= has_present1;
    } else {
        out.push((vtable, has_present1));
    }
}

unsafe fn patch_slot(vtable: usize, slot: usize, replacement: usize) -> Result<(), String> {
    let pointer = (vtable as *mut usize).add(slot);
    let mut old_protection = windows::Win32::System::Memory::PAGE_PROTECTION_FLAGS(0);
    VirtualProtect(
        pointer as *const c_void,
        size_of::<usize>(),
        PAGE_READWRITE,
        &mut old_protection,
    )
    .map_err(|error| format!("VirtualProtect: {error}"))?;
    *pointer = replacement;
    let mut ignored = windows::Win32::System::Memory::PAGE_PROTECTION_FLAGS(0);
    let restore = VirtualProtect(
        pointer as *const c_void,
        size_of::<usize>(),
        old_protection,
        &mut ignored,
    );
    restore.map_err(|error| format!("VirtualProtect restore: {error}"))
}

unsafe fn install_hooks() -> Result<(), String> {
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        w!("AueraOverlay"),
        WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        None,
        None,
    )
    .map_err(|error| format!("ventana temporal: {error}"))?;

    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: 1,
            Height: 1,
            RefreshRate: DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            },
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            ScanlineOrdering: Default::default(),
            Scaling: Default::default(),
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 1,
        OutputWindow: hwnd,
        Windowed: TRUE,
        SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
        Flags: 0,
    };

    let mut swapchain: Option<IDXGISwapChain> = None;
    let mut last_error = String::new();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        swapchain = None;
        let result = D3D11CreateDeviceAndSwapChain(
            None::<&IDXGIAdapter>,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swapchain),
            None,
            None,
            None,
        );
        if let Err(error) = result {
            last_error = error.to_string();
        }
        if swapchain.is_some() {
            break;
        }
    }
    let Some(chain) = swapchain else {
        let _ = DestroyWindow(hwnd);
        return Err(format!("swapchain temporal: {last_error}"));
    };

    let mut interfaces: Vec<(usize, bool)> = Vec::new();
    inspect_vtable(&chain, false, &mut interfaces);
    if let Ok(chain1) = chain.cast::<IDXGISwapChain1>() {
        inspect_vtable(&chain1, true, &mut interfaces);
    }
    if let Ok(chain2) = chain.cast::<IDXGISwapChain2>() {
        inspect_vtable(&chain2, true, &mut interfaces);
    }
    if let Ok(chain3) = chain.cast::<IDXGISwapChain3>() {
        inspect_vtable(&chain3, true, &mut interfaces);
    }
    if let Ok(chain4) = chain.cast::<IDXGISwapChain4>() {
        inspect_vtable(&chain4, true, &mut interfaces);
    }

    let mut present = Vec::new();
    let mut present1 = Vec::new();
    for (vtable, has_present1) in &interfaces {
        let base = *vtable as *const usize;
        let old_present = *base.add(PRESENT_SLOT);
        if old_present == 0 {
            continue;
        }
        if !present.iter().any(|(known, _)| *known == *vtable) {
            present.push((*vtable, old_present));
        }
        if *has_present1 {
            let old_present1 = *base.add(PRESENT1_SLOT);
            if old_present1 != 0 && !present1.iter().any(|(known, _)| *known == *vtable) {
                present1.push((*vtable, old_present1));
            }
        }
    }
    drop(chain);
    let _ = DestroyWindow(hwnd);

    if present.is_empty() {
        return Err("no se encontró Present de DXGI".into());
    }
    let _ = PRESENT_TABLE.set(present.clone());
    let _ = PRESENT1_TABLE.set(present1.clone());

    for (vtable, _) in &present {
        patch_slot(*vtable, PRESENT_SLOT, present_hook as *const () as usize)?;
    }
    for (vtable, _) in &present1 {
        patch_slot(*vtable, PRESENT1_SLOT, present1_hook as *const () as usize)?;
    }
    log(&format!(
        "hook: {} vtable(s), {} Present1",
        present.len(),
        present1.len()
    ));
    Ok(())
}

unsafe fn draw_for(this: *mut c_void) {
    if FAILED.load(Ordering::Acquire) {
        return;
    }
    let panels = current_panels();
    let Some(last_id) = panels.iter().map(|panel| panel.id).max() else {
        return;
    };
    let swapchain = std::mem::ManuallyDrop::new(Interface::from_raw(this));
    let (device, context) = match extract_device(&swapchain) {
        Ok(value) => value,
        Err(error) => {
            note_error(last_id, &error);
            return;
        }
    };
    let mut guard = match renderer_slot().try_lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    let valid = guard
        .as_ref()
        .map(|renderer: &DxRenderer| renderer.matches(&device, &context))
        .unwrap_or(false);
    if !valid {
        *guard = None;
        match DxRenderer::new(device, context) {
            Ok(renderer) => *guard = Some(renderer),
            Err(error) => {
                note_error(last_id, &error);
                return;
            }
        }
    }
    if let Some(renderer) = guard.as_mut() {
        match renderer.draw(&swapchain, &panels) {
            Ok(()) => {
                FAILURES.store(0, Ordering::Release);
                for panel in &panels {
                    mark_rendered(panel.id);
                }
                if LAST_DRAW_ID.swap(last_id, Ordering::AcqRel) != last_id {
                    log(&format!("dx: paneles dibujados hasta {}", last_id));
                }
            }
            Err(error) => {
                *guard = None;
                note_error(last_id, &error);
            }
        }
    }
}

fn note_error(toast_id: u64, error: &str) {
    if error.is_empty() {
        return;
    }
    let count = FAILURES.fetch_add(1, Ordering::AcqRel) + 1;
    if LAST_ERROR_ID.swap(toast_id, Ordering::AcqRel) != toast_id {
        log(&format!("dx: {error}"));
    }
    if count >= 5 {
        FAILED.store(true, Ordering::Release);
        log("dx: overlay desactivado tras varios errores");
    }
}

unsafe fn run_draw(this: *mut c_void) {
    if IN_HOOK.with(Cell::get) {
        return;
    }
    IN_HOOK.with(|inside| inside.set(true));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw_for(this)));
    if result.is_err() {
        FAILED.store(true, Ordering::Release);
        log("dx: pánico capturado; overlay desactivado");
    }
    IN_HOOK.with(|inside| inside.set(false));
}

unsafe extern "system" fn present_hook(
    this: *mut c_void,
    sync_interval: u32,
    flags: DXGI_PRESENT,
) -> HRESULT {
    let original = original_present(this);
    record_frame("dx");
    run_draw(this);
    match original {
        Some(present) => present(this, sync_interval, flags),
        None => HRESULT(0),
    }
}

unsafe extern "system" fn present1_hook(
    this: *mut c_void,
    sync_interval: u32,
    flags: DXGI_PRESENT,
    parameters: *const DXGI_PRESENT_PARAMETERS,
) -> HRESULT {
    let original = original_present1(this);
    record_frame("dx");
    run_draw(this);
    match original {
        Some(present) => present(this, sync_interval, flags, parameters),
        None => HRESULT(0),
    }
}

unsafe fn setup() {
    if common::configured_socket().is_none() {
        return;
    }
    start_socket_server();
    if let Err(error) = install_hooks() {
        log(&format!("hook: {error}"));
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    _instance: HINSTANCE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    if reason == 1 {
        std::thread::spawn(|| {
            let _ = std::panic::catch_unwind(|| unsafe { setup() });
        });
    }
    TRUE
}
