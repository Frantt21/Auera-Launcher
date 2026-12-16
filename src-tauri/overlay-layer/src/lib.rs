#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)]
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ash::vk;
use ash::vk::Handle;

mod gl;
mod render;

type PfnGetInstanceProcAddr = unsafe extern "system" fn(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction;
type PfnGetDeviceProcAddr = unsafe extern "system" fn(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction;
type PfnGetPhysicalDeviceProcAddr = unsafe extern "system" fn(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction;
type PfnCreateInstance = unsafe extern "system" fn(
    create_info: *const vk::InstanceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    instance: *mut vk::Instance,
) -> vk::Result;
type PfnDestroyInstance =
    unsafe extern "system" fn(instance: vk::Instance, allocator: *const vk::AllocationCallbacks<'_>);
type PfnCreateDevice = unsafe extern "system" fn(
    physical_device: vk::PhysicalDevice,
    create_info: *const vk::DeviceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    device: *mut vk::Device,
) -> vk::Result;
type PfnDestroyDevice =
    unsafe extern "system" fn(device: vk::Device, allocator: *const vk::AllocationCallbacks<'_>);
type PfnGetDeviceQueue = unsafe extern "system" fn(
    device: vk::Device,
    queue_family_index: u32,
    queue_index: u32,
    queue: *mut vk::Queue,
);
type PfnGetDeviceQueue2 = unsafe extern "system" fn(
    device: vk::Device,
    info: *const vk::DeviceQueueInfo2<'_>,
    queue: *mut vk::Queue,
);
type PfnEnumeratePhysicalDevices = unsafe extern "system" fn(
    instance: vk::Instance,
    count: *mut u32,
    devices: *mut vk::PhysicalDevice,
) -> vk::Result;
type PfnQueuePresent = unsafe extern "system" fn(
    queue: vk::Queue,
    present_info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result;
type PfnCreateSwapchainKHR = unsafe extern "system" fn(
    device: vk::Device,
    create_info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result;
type PfnDestroySwapchainKHR = unsafe extern "system" fn(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks<'_>,
);
type PfnGetSwapchainImagesKHR = unsafe extern "system" fn(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    count: *mut u32,
    images: *mut vk::Image,
) -> vk::Result;
type PfnGetPhysicalDeviceMemoryProperties = unsafe extern "system" fn(
    physical_device: vk::PhysicalDevice,
    properties: *mut vk::PhysicalDeviceMemoryProperties,
);

const VK_LAYER_LINK_INFO: u32 = 0;

#[repr(C)]
pub struct VkNegotiateLayerInterface {
    s_type: u32,
    p_next: *mut c_void,
    loader_layer_interface_version: u32,
    pfn_get_instance_proc_addr: Option<PfnGetInstanceProcAddr>,
    pfn_get_device_proc_addr: Option<PfnGetDeviceProcAddr>,
    pfn_get_physical_device_proc_addr: Option<PfnGetPhysicalDeviceProcAddr>,
}

#[repr(C)]
struct VkLayerInstanceLink {
    p_next: *mut VkLayerInstanceLink,
    pfn_next_get_instance_proc_addr: Option<PfnGetInstanceProcAddr>,
    pfn_next_get_physical_device_proc_addr: Option<PfnGetPhysicalDeviceProcAddr>,
}

#[repr(C)]
struct VkLayerInstanceCreateInfo {
    s_type: vk::StructureType,
    p_next: *const c_void,
    function: u32,
    u: VkLayerInstanceCreateInfoUnion,
}

#[repr(C)]
union VkLayerInstanceCreateInfoUnion {
    p_layer_info: *mut VkLayerInstanceLink,
}

#[repr(C)]
struct VkLayerDeviceLink {
    p_next: *mut VkLayerDeviceLink,
    pfn_next_get_instance_proc_addr: Option<PfnGetInstanceProcAddr>,
    pfn_next_get_device_proc_addr: Option<PfnGetDeviceProcAddr>,
}

#[repr(C)]
struct VkLayerDeviceCreateInfo {
    s_type: vk::StructureType,
    p_next: *const c_void,
    function: u32,
    u: VkLayerDeviceCreateInfoUnion,
}

#[repr(C)]
union VkLayerDeviceCreateInfoUnion {
    p_layer_info: *mut VkLayerDeviceLink,
}

struct InstanceData {
    next_gipa: Option<PfnGetInstanceProcAddr>,
    next_gpdpa: Option<PfnGetPhysicalDeviceProcAddr>,
}

struct SwapchainInfo {
    renderer: Option<render::OverlayRenderer>,
}

struct DeviceData {
    ash: Arc<ash::Device>,
    next_gdpa: Option<PfnGetDeviceProcAddr>,
    next_create_swapchain: Option<PfnCreateSwapchainKHR>,
    next_destroy_swapchain: Option<PfnDestroySwapchainKHR>,
    next_get_swapchain_images: Option<PfnGetSwapchainImagesKHR>,
    graphics_family: u32,
    memory_properties: vk::PhysicalDeviceMemoryProperties,
    swapchains: HashMap<u64, SwapchainInfo>,
}

static INSTANCES: OnceLock<Mutex<HashMap<u64, InstanceData>>> = OnceLock::new();
static DEVICES: OnceLock<Mutex<HashMap<u64, DeviceData>>> = OnceLock::new();
static QUEUES: OnceLock<Mutex<HashMap<u64, u64>>> = OnceLock::new();
static TOAST: OnceLock<Mutex<Option<Toast>>> = OnceLock::new();
static TOAST_ID: AtomicU64 = AtomicU64::new(1);
static SOCKET_STARTED: OnceLock<()> = OnceLock::new();

const SOCKET_MAGIC: u32 = 0x5245_5541;
const SOCKET_VERSION: u32 = 1;

#[derive(Clone)]
pub(crate) struct Toast {
    pub(crate) id: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Arc<Vec<u8>>,
    pub(crate) scale: f32,
    pub(crate) expires: Instant,
}

fn instances() -> &'static Mutex<HashMap<u64, InstanceData>> {
    INSTANCES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn devices() -> &'static Mutex<HashMap<u64, DeviceData>> {
    DEVICES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn queues() -> &'static Mutex<HashMap<u64, u64>> {
    QUEUES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn toast_slot() -> &'static Mutex<Option<Toast>> {
    TOAST.get_or_init(|| Mutex::new(None))
}

pub(crate) fn start_socket_server() {
    let Some(path) = std::env::var_os("AUERA_OVERLAY_SOCKET").map(std::path::PathBuf::from) else {
        return;
    };
    SOCKET_STARTED.get_or_init(|| {
        std::thread::spawn(move || {
            let _ = std::fs::remove_file(&path);
            let listener = match UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(error) => {
                    log(&format!("socket: bind {}: {error}", path.display()));
                    return;
                }
            };
            log(&format!("socket: listening {}", path.display()));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(
                    &path,
                    std::fs::Permissions::from_mode(0o600),
                );
            }
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    log("socket: accept error");
                    continue;
                };
                if let Some(toast) = read_toast(&mut stream) {
                    log(&format!("toast: {}x{}", toast.width, toast.height));
                    if let Ok(mut slot) = toast_slot().lock() {
                        *slot = Some(toast);
                    }
                    let _ = stream.write_all(&[1]);
                }
            }
            let _ = std::fs::remove_file(&path);
        });
    });
}

fn read_toast(stream: &mut UnixStream) -> Option<Toast> {
    let mut header = [0_u8; 28];
    stream.read_exact(&mut header).ok()?;
    let magic = u32::from_le_bytes(header[0..4].try_into().ok()?);
    let version = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let ttl = u32::from_le_bytes(header[16..20].try_into().ok()?);
    let data_len = u32::from_le_bytes(header[20..24].try_into().ok()?);
    let scale = f32::from_le_bytes(header[24..28].try_into().ok()?).clamp(0.5, 4.0);
    if magic != SOCKET_MAGIC || version != SOCKET_VERSION {
        return None;
    }
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let expected = width as usize * height as usize * 4;
    if data_len as usize != expected {
        return None;
    }
    let mut data = vec![0_u8; expected];
    stream.read_exact(&mut data).ok()?;
    let ttl = ttl.clamp(500, 10_000) as u64;
    Some(Toast {
        id: TOAST_ID.fetch_add(1, Ordering::Relaxed),
        width,
        height,
        data: Arc::new(data),
        scale,
        expires: Instant::now() + Duration::from_millis(ttl),
    })
}

pub(crate) fn current_toast() -> Option<Toast> {
    let mut slot = toast_slot().lock().ok()?;
    let toast = slot.as_ref()?;
    if toast.expires <= Instant::now() {
        *slot = None;
        return None;
    }
    Some(toast.clone())
}

pub(crate) fn log(message: &str) {
    use std::io::Write;
    let Some(path) = std::env::var_os("AUERA_OVERLAY_LOG") else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}

fn name(ptr: *const c_char) -> Option<&'static CStr> {
    (!ptr.is_null()).then(|| unsafe { CStr::from_ptr(ptr) })
}

fn as_void<T: Copy>(function: T) -> vk::PFN_vkVoidFunction {
    Some(unsafe { std::mem::transmute_copy::<T, unsafe extern "system" fn()>(&function) })
}

unsafe fn next_instance_fn<T: Copy>(
    gipa: Option<PfnGetInstanceProcAddr>,
    instance: vk::Instance,
    function: &CStr,
) -> Option<T> {
    let raw = gipa?(instance, function.as_ptr())?;
    Some(std::mem::transmute_copy::<unsafe extern "system" fn(), T>(&raw))
}

unsafe fn next_device_fn<T: Copy>(
    gdpa: Option<PfnGetDeviceProcAddr>,
    device: vk::Device,
    function: &CStr,
) -> Option<T> {
    let raw = gdpa?(device, function.as_ptr())?;
    Some(std::mem::transmute_copy::<unsafe extern "system" fn(), T>(&raw))
}

unsafe fn call_next_destroy_instance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks,
    gipa: Option<PfnGetInstanceProcAddr>,
) {
    if let Some(destroy) =
        next_instance_fn::<PfnDestroyInstance>(gipa, instance, c"vkDestroyInstance")
    {
        destroy(instance, allocator);
    }
}

unsafe fn call_next_destroy_device(
    device: vk::Device,
    allocator: *const vk::AllocationCallbacks,
    gdpa: Option<PfnGetDeviceProcAddr>,
) {
    if let Some(destroy) =
        next_device_fn::<PfnDestroyDevice>(gdpa, device, c"vkDestroyDevice")
    {
        destroy(device, allocator);
    }
}

#[no_mangle]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    version: *mut VkNegotiateLayerInterface,
) -> vk::Result {
    let Some(version) = version.as_mut() else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if version.loader_layer_interface_version < 1 {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    version.loader_layer_interface_version = 2;
    version.pfn_get_instance_proc_addr = Some(vkGetInstanceProcAddr);
    version.pfn_get_device_proc_addr = Some(vkGetDeviceProcAddr);
    version.pfn_get_physical_device_proc_addr = Some(vk_layerGetPhysicalDeviceProcAddr);
    vk::Result::SUCCESS
}

#[no_mangle]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    instance: vk::Instance,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let p_name = name(p_name)?;
    if p_name.to_bytes() == b"vkCreateInstance" {
        return as_void::<PfnCreateInstance>(vkCreateInstance);
    }
    if p_name.to_bytes() == b"vkGetInstanceProcAddr" {
        return as_void::<PfnGetInstanceProcAddr>(vkGetInstanceProcAddr);
    }
    if instance == vk::Instance::null() {
        return match p_name.to_bytes() {
            b"vkCreateInstance" => {
                as_void::<PfnCreateInstance>(vkCreateInstance)
            }
            b"vkGetInstanceProcAddr" => {
                as_void::<Option<PfnGetInstanceProcAddr>>(Some(vkGetInstanceProcAddr))
            }
            _ => None,
        };
    }

    let next = instances()
        .lock()
        .ok()
        .and_then(|map| map.get(&instance.as_raw()).and_then(|data| data.next_gipa));

    match p_name.to_bytes() {
        b"vkGetInstanceProcAddr" => {
            as_void::<Option<PfnGetInstanceProcAddr>>(Some(vkGetInstanceProcAddr))
        }
        b"vkDestroyInstance" => {
            as_void::<PfnDestroyInstance>(vkDestroyInstance)
        }
        b"vkCreateDevice" => as_void::<PfnCreateDevice>(vkCreateDevice),
        b"vkGetDeviceProcAddr" => {
            as_void::<Option<PfnGetDeviceProcAddr>>(Some(vkGetDeviceProcAddr))
        }
        b"vkGetDeviceQueue" => as_void::<PfnGetDeviceQueue>(vkGetDeviceQueue),
        b"vkGetDeviceQueue2" => as_void::<PfnGetDeviceQueue2>(vkGetDeviceQueue2),
        b"vkQueuePresentKHR" => as_void::<PfnQueuePresent>(vkQueuePresentKHR),
        b"vkCreateSwapchainKHR" => as_void::<PfnCreateSwapchainKHR>(vkCreateSwapchainKHR),
        b"vkDestroySwapchainKHR" => as_void::<PfnDestroySwapchainKHR>(vkDestroySwapchainKHR),
        b"vkDestroyDevice" => as_void::<PfnDestroyDevice>(vkDestroyDevice),
        _ => next?(instance, p_name.as_ptr()),
    }
}

#[no_mangle]
pub unsafe extern "system" fn vk_layerGetPhysicalDeviceProcAddr(
    instance: vk::Instance,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let next = instances()
        .lock()
        .ok()
        .and_then(|map| map.get(&instance.as_raw()).and_then(|data| data.next_gpdpa));
    next?(instance, p_name)
}

#[no_mangle]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    device: vk::Device,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let p_name = name(p_name)?;
    let next = devices()
        .lock()
        .ok()
        .and_then(|map| map.get(&device.as_raw()).and_then(|data| data.next_gdpa));

    match p_name.to_bytes() {
        b"vkGetDeviceProcAddr" => {
            as_void::<Option<PfnGetDeviceProcAddr>>(Some(vkGetDeviceProcAddr))
        }
        b"vkDestroyDevice" => as_void::<PfnDestroyDevice>(vkDestroyDevice),
        b"vkGetDeviceQueue" => as_void::<PfnGetDeviceQueue>(vkGetDeviceQueue),
        b"vkGetDeviceQueue2" => as_void::<PfnGetDeviceQueue2>(vkGetDeviceQueue2),
        b"vkQueuePresentKHR" => as_void::<PfnQueuePresent>(vkQueuePresentKHR),
        b"vkCreateSwapchainKHR" => as_void::<PfnCreateSwapchainKHR>(vkCreateSwapchainKHR),
        b"vkDestroySwapchainKHR" => as_void::<PfnDestroySwapchainKHR>(vkDestroySwapchainKHR),
        _ => next?(device, p_name.as_ptr()),
    }
}

#[no_mangle]
pub unsafe extern "system" fn vkCreateInstance(
    create_info: *const vk::InstanceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    instance: *mut vk::Instance,
) -> vk::Result {
    let Some(create_info) = create_info.as_ref() else {
        log("createInstance: null create_info");
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let mut next_gipa = None;
    let mut next_gpdpa = None;
    let mut linked = false;
    let local = *create_info;
    let mut current = local.p_next as *mut vk::BaseOutStructure;
    while let Some(header) = current.as_ref() {
        let next = header.p_next as *mut vk::BaseOutStructure;
        if header.s_type == vk::StructureType::LOADER_INSTANCE_CREATE_INFO {
            let info = &mut *(current as *mut VkLayerInstanceCreateInfo);
            if info.function == VK_LAYER_LINK_INFO {
                if let Some(link) = info.u.p_layer_info.as_mut() {
                    next_gipa = link.pfn_next_get_instance_proc_addr;
                    next_gpdpa = link.pfn_next_get_physical_device_proc_addr;
                    info.u.p_layer_info = link.p_next;
                    linked = true;
                }
            }
        }
        current = next;
    }
    if !linked {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let Some(create) = next_instance_fn::<PfnCreateInstance>(
        next_gipa,
        vk::Instance::null(),
        c"vkCreateInstance",
    ) else {
        log("createInstance: next vkCreateInstance missing");
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let result = create(&local, allocator, instance);
    if result == vk::Result::SUCCESS && !instance.is_null() {
        log("layer: instance");
        start_socket_server();
        if let Ok(mut map) = instances().lock() {
            map.insert(
                (*instance).as_raw(),
                InstanceData {
                    next_gipa,
                    next_gpdpa,
                },
            );
        }
    }
    result
}

#[no_mangle]
pub unsafe extern "system" fn vkDestroyInstance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks,
) {
    if let Some(data) = instances()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&instance.as_raw()))
    {
        call_next_destroy_instance(instance, allocator, data.next_gipa);
    }
}

unsafe fn instance_for_physical_device(
    physical_device: vk::PhysicalDevice,
) -> Option<vk::Instance> {
    let known: Vec<(u64, Option<PfnGetInstanceProcAddr>)> = instances()
        .lock()
        .ok()?
        .iter()
        .map(|(raw, data)| (*raw, data.next_gipa))
        .collect();
    for (raw, gipa) in known {
        let instance = vk::Instance::from_raw(raw);
        let Some(enumerate) = next_instance_fn::<PfnEnumeratePhysicalDevices>(
            gipa,
            instance,
            c"vkEnumeratePhysicalDevices",
        ) else {
            continue;
        };
        let mut count = 0;
        let _ = enumerate(instance, &mut count, std::ptr::null_mut());
        if count == 0 {
            continue;
        }
        let mut devices = vec![vk::PhysicalDevice::null(); count as usize];
        if enumerate(instance, &mut count, devices.as_mut_ptr()) != vk::Result::SUCCESS {
            continue;
        }
        if devices.contains(&physical_device) {
            return Some(instance);
        }
    }
    None
}

#[no_mangle]
pub unsafe extern "system" fn vkCreateDevice(
    physical_device: vk::PhysicalDevice,
    create_info: *const vk::DeviceCreateInfo,
    allocator: *const vk::AllocationCallbacks,
    device: *mut vk::Device,
) -> vk::Result {
    let Some(create_info) = create_info.as_ref() else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(instance) = instance_for_physical_device(physical_device) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let mut next_gipa = None;
    let mut next_gdpa = None;
    let mut linked = false;
    let local = *create_info;
    let mut current = local.p_next as *mut vk::BaseOutStructure;
    while let Some(header) = current.as_ref() {
        let next = header.p_next as *mut vk::BaseOutStructure;
        if header.s_type == vk::StructureType::LOADER_DEVICE_CREATE_INFO {
            let info = &mut *(current as *mut VkLayerDeviceCreateInfo);
            if info.function == VK_LAYER_LINK_INFO {
                if let Some(link) = info.u.p_layer_info.as_mut() {
                    next_gipa = link.pfn_next_get_instance_proc_addr;
                    next_gdpa = link.pfn_next_get_device_proc_addr;
                    info.u.p_layer_info = link.p_next;
                    linked = true;
                }
            }
        }
        current = next;
    }
    if !linked {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let Some(create) = next_instance_fn::<PfnCreateDevice>(
        next_gipa,
        instance,
        c"vkCreateDevice",
    ) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let result = create(physical_device, &local, allocator, device);
    if result != vk::Result::SUCCESS || device.is_null() {
        return result;
    }
    let Some(load) = next_gdpa else {
        return result;
    };
    let ash = ash::Device::load_with(
        |function| match load(*device, function.as_ptr()) {
            Some(function) => function as *const c_void,
            None => std::ptr::null(),
        },
        *device,
    );
    let family = if local.queue_create_info_count > 0 && !local.p_queue_create_infos.is_null() {
        (*local.p_queue_create_infos).queue_family_index
    } else {
        0
    };
    let mut memory_properties = vk::PhysicalDeviceMemoryProperties::default();
    if let Some(get_properties) =
        next_instance_fn::<PfnGetPhysicalDeviceMemoryProperties>(
            next_gipa,
            instance,
            c"vkGetPhysicalDeviceMemoryProperties",
        )
    {
        get_properties(physical_device, &mut memory_properties);
    }
    let next_create_swapchain = next_device_fn::<PfnCreateSwapchainKHR>(
        Some(load),
        *device,
        c"vkCreateSwapchainKHR",
    );
    let next_destroy_swapchain = next_device_fn::<PfnDestroySwapchainKHR>(
        Some(load),
        *device,
        c"vkDestroySwapchainKHR",
    );
    let next_get_swapchain_images = next_device_fn::<PfnGetSwapchainImagesKHR>(
        Some(load),
        *device,
        c"vkGetSwapchainImagesKHR",
    );
    log("layer: device");
    if let Ok(mut map) = devices().lock() {
        map.insert(
            (*device).as_raw(),
            DeviceData {
                ash: Arc::new(ash),
                next_gdpa: Some(load),
                next_create_swapchain,
                next_destroy_swapchain,
                next_get_swapchain_images,
                graphics_family: family,
                memory_properties,
                swapchains: HashMap::new(),
            },
        );
    }
    result
}

#[no_mangle]
pub unsafe extern "system" fn vkDestroyDevice(
    device: vk::Device,
    allocator: *const vk::AllocationCallbacks,
) {
    if let Some(mut data) = devices()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&device.as_raw()))
    {
        for (_, swapchain) in data.swapchains.drain() {
            if let Some(mut renderer) = swapchain.renderer {
                renderer.destroy(&data.ash);
            }
        }
        call_next_destroy_device(device, allocator, data.next_gdpa);
    }
}

#[no_mangle]
pub unsafe extern "system" fn vkGetDeviceQueue(
    device: vk::Device,
    queue_family_index: u32,
    queue_index: u32,
    queue: *mut vk::Queue,
) {
    let data = devices()
        .lock()
        .ok()
        .and_then(|map| map.get(&device.as_raw()).map(|data| data.ash.clone()));
    if let Some(data) = data {
        let value = data.get_device_queue(queue_family_index, queue_index);
        if let Some(queue) = queue.as_mut() {
            *queue = value;
            if let Ok(mut map) = queues().lock() {
                map.insert(value.as_raw(), device.as_raw());
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn vkGetDeviceQueue2(
    device: vk::Device,
    info: *const vk::DeviceQueueInfo2,
    queue: *mut vk::Queue,
) {
    let Some(info) = info.as_ref() else {
        return;
    };
    let data = devices()
        .lock()
        .ok()
        .and_then(|map| map.get(&device.as_raw()).map(|data| data.ash.clone()));
    if let Some(data) = data {
        let value = data.get_device_queue2(info);
        if let Some(queue) = queue.as_mut() {
            *queue = value;
            if let Ok(mut map) = queues().lock() {
                map.insert(value.as_raw(), device.as_raw());
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn vkCreateSwapchainKHR(
    device: vk::Device,
    create_info: *const vk::SwapchainCreateInfoKHR,
    allocator: *const vk::AllocationCallbacks,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    let Some(create_info) = create_info.as_ref() else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(swapchain) = swapchain.as_mut() else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let (next_create, next_get, ash, family, memory) = match devices().lock() {
        Ok(map) => match map.get(&device.as_raw()) {
            Some(data) => (
                data.next_create_swapchain,
                data.next_get_swapchain_images,
                data.ash.clone(),
                data.graphics_family,
                data.memory_properties,
            ),
            None => return vk::Result::ERROR_INITIALIZATION_FAILED,
        },
        Err(_) => return vk::Result::ERROR_INITIALIZATION_FAILED,
    };
    let Some(next_create) = next_create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let result = next_create(device, create_info, allocator, swapchain);
    if result != vk::Result::SUCCESS {
        return result;
    }
    let Some(next_get) = next_get else {
        return result;
    };
    let mut count = 0;
    let _ = next_get(device, *swapchain, &mut count, std::ptr::null_mut());
    if count == 0 {
        return result;
    }
    let mut images = vec![vk::Image::null(); count as usize];
    let get_result = next_get(device, *swapchain, &mut count, images.as_mut_ptr());
    if get_result != vk::Result::SUCCESS && get_result != vk::Result::INCOMPLETE {
        log(&format!("swapchain: images {get_result:?}"));
        return result;
    }
    images.truncate(count as usize);
    let renderer = match render::OverlayRenderer::new(
        &ash,
        create_info.image_format,
        create_info.image_extent,
        &images,
        family,
        memory,
    ) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            log(&format!("swapchain: renderer {error}"));
            None
        }
    };
    log(&format!("layer: swapchain renderer={}", renderer.is_some()));
    if let Ok(mut map) = devices().lock() {
        if let Some(data) = map.get_mut(&device.as_raw()) {
            data.swapchains.insert(
                swapchain.as_raw(),
                SwapchainInfo { renderer },
            );
        }
    }
    result
}

#[no_mangle]
pub unsafe extern "system" fn vkDestroySwapchainKHR(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks,
) {
    let next = match devices().lock() {
        Ok(mut map) => match map.get_mut(&device.as_raw()) {
            Some(data) => {
                let next = data.next_destroy_swapchain;
                if let Some(mut info) = data.swapchains.remove(&swapchain.as_raw()) {
                    if let Some(mut renderer) = info.renderer.take() {
                        renderer.destroy(&data.ash);
                    }
                }
                next
            }
            None => None,
        },
        Err(_) => None,
    };
    if let Some(destroy) = next {
        destroy(device, swapchain, allocator);
    }
}

#[no_mangle]
pub unsafe extern "system" fn vkQueuePresentKHR(
    queue: vk::Queue,
    present_info: *const vk::PresentInfoKHR,
) -> vk::Result {
    let Some(present_info) = present_info.as_ref() else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let device = queues()
        .lock()
        .ok()
        .and_then(|map| map.get(&queue.as_raw()).copied());
    let Some(device) = device else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(next) = devices()
        .lock()
        .ok()
        .and_then(|map| map.get(&device).and_then(|data| data.next_gdpa))
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(present) = next_device_fn::<PfnQueuePresent>(
        Some(next),
        vk::Device::from_raw(device),
        c"vkQueuePresentKHR",
    ) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if let Some(toast) = current_toast() {
        if present_info.swapchain_count > 0
            && !present_info.p_swapchains.is_null()
            && !present_info.p_image_indices.is_null()
        {
            if let Ok(mut map) = devices().lock() {
                if let Some(data) = map.get_mut(&device) {
                    let ash = data.ash.clone();
                    for index in 0..present_info.swapchain_count as usize {
                        let swapchain = *present_info.p_swapchains.add(index);
                        let image = *present_info.p_image_indices.add(index);
                        if let Some(info) = data.swapchains.get_mut(&swapchain.as_raw()) {
                            if let Some(renderer) = info.renderer.as_mut() {
                                if let Err(error) =
                                    renderer.draw(&ash, queue, image, &toast, &[])
                                {
                                    log(&format!("present: {error}"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    present(queue, present_info)
}
