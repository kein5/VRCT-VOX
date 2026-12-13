//! SteamVR through the OpenVR C API (`openvr_api`), loaded when the overlay connects.
//!
//! The library is not linked: a build needs no OpenVR SDK, and a machine without it runs
//! everything else. The function tables are those of OpenVR 2.12 (`IVRSystem_023`,
//! `IVROverlay_028`, `IVRApplications_007`, `IVRRenderModels_006`), the version the Python sidecar's pyopenvr
//! 2.12.1401 shipped. They are called by position; each position is declared with its
//! function's name, and the tests check every one against pyopenvr's tables
//! ([`astarot_openvr_client::fn_table!`]).
//!
//! The library is looked for where `astarot-openvr-client` looks for it for the whole process
//! ([`astarot_openvr_client::candidates`]): `ASTAROT_OPENVR_API` (or `VRCT_OPENVR_API`), the
//! file beside the executable, the one the app ships (`_internal/openvr`, which the core
//! registers at start), then the system's library path.

use crate::math::{Mat34, Mat4, Vec3};
use crate::runtime::{
    ApplicationError, ControllerState, Device, HMD, Hand, Handle, INVALID_DEVICE, Intersection, MAX_DEVICES, SceneApp, Session,
    TextureSlot, Vr, VrError,
};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use astarot_openvr_client::{FnTable, StringBuffer};

/// `k_unMaxApplicationKeyLength`.
const MAX_APPLICATION_KEY: usize = 128;
/// The largest buffer an application's string property gets, however much SteamVR asks for.
const MAX_PROPERTY_SIZE: usize = 65536;
/// The buffer for a device's render model name (`k_unMaxPropertyStringSize` is 32 KiB; the names
/// are short).
const RENDER_MODEL_NAME_SIZE: usize = 256;
/// `VRApplicationProperty_Name_String`.
const PROPERTY_NAME: i32 = 0;
/// `VRApplicationProperty_BinaryPath_String`.
const PROPERTY_BINARY_PATH: i32 = 13;
/// `VRApplicationError_PropertyNotSet`.
const PROPERTY_NOT_SET: i32 = 201;
/// `Prop_RenderModelName_String`.
const PROP_RENDER_MODEL_NAME: i32 = 1003;
/// `sizeof(VRControllerState_t)`: packed to 4 bytes outside Windows, like `VREvent_t`.
const CONTROLLER_STATE_SIZE: usize = if cfg!(windows) { 64 } else { 60 };
/// Where `ulButtonPressed` and `rAxis[0]` sit in it.
const CONTROLLER_PRESSED_AT: usize = if cfg!(windows) { 8 } else { 4 };
const CONTROLLER_AXIS_AT: usize = if cfg!(windows) { 24 } else { 20 };
const UNIVERSE_STANDING: i32 = 1;
const ROLE_LEFT: i32 = 1;
const ROLE_RIGHT: i32 = 2;
const EVENT_QUIT: u32 = 700;
/// `sizeof(VREvent_t)`: packed to 4 bytes outside Windows.
const EVENT_SIZE: usize = if cfg!(windows) { 64 } else { 60 };
const TEXTURE_DIRECTX: i32 = 0;
const COLOR_SPACE_AUTO: i32 = 0;
/// `k_EDeviceActivityLevel_Unknown`, `_UserInteraction`, `_UserInteraction_Timeout`.
const WORN_LEVELS: [i32; 3] = [-1, 1, 2];

// Positions in the function tables (the order of openvr_capi.h), each with the name of the
// function there in pyopenvr. The tests below check every one: a wrong position calls another
// function without any error (#610).
mod system {
    astarot_openvr_client::fn_table! {
        pub TABLE = "IVRSystem_023";
        #[cfg(any(windows, test))]
        DXGI_OUTPUT_INFO = 7 => "getDXGIOutputInfo",
        DEVICE_TO_ABSOLUTE_TRACKING_POSE = 11 => "getDeviceToAbsoluteTrackingPose",
        ACTIVITY_LEVEL = 15 => "getTrackedDeviceActivityLevel",
        INDEX_FOR_CONTROLLER_ROLE = 17 => "getTrackedDeviceIndexForControllerRole",
        IS_CONNECTED = 20 => "isTrackedDeviceConnected",
        STRING_PROPERTY = 27 => "getStringTrackedDeviceProperty",
        POLL_NEXT_EVENT = 29 => "pollNextEvent",
        CONTROLLER_STATE = 34 => "getControllerState",
    }
}
mod render_models {
    astarot_openvr_client::fn_table! {
        pub TABLE = "IVRRenderModels_006";
        COMPONENT_STATE = 14 => "getComponentState",
    }
}
mod overlay {
    astarot_openvr_client::fn_table! {
        pub TABLE = "IVROverlay_028";
        CREATE = 1 => "createOverlay",
        DESTROY = 3 => "destroyOverlay",
        SET_COLOR = 14 => "setOverlayColor",
        SET_ALPHA = 16 => "setOverlayAlpha",
        SET_SORT_ORDER = 20 => "setOverlaySortOrder",
        SET_WIDTH = 22 => "setOverlayWidthInMeters",
        SET_TEXTURE_BOUNDS = 30 => "setOverlayTextureBounds",
        SET_TRANSFORM_ABSOLUTE = 33 => "setOverlayTransformAbsolute",
        SET_TRANSFORM_RELATIVE = 35 => "setOverlayTransformTrackedDeviceRelative",
        SHOW = 43 => "showOverlay",
        HIDE = 44 => "hideOverlay",
        COMPUTE_INTERSECTION = 53 => "computeOverlayIntersection",
        SET_TEXTURE = 60 => "setOverlayTexture",
        SET_RAW = 62 => "setOverlayRaw",
    }
}
mod applications {
    astarot_openvr_client::fn_table! {
        pub TABLE = "IVRApplications_007";
        ADD_MANIFEST = 0 => "addApplicationManifest",
        REMOVE_MANIFEST = 1 => "removeApplicationManifest",
        IS_INSTALLED = 2 => "isApplicationInstalled",
        KEY_BY_PROCESS_ID = 5 => "getApplicationKeyByProcessId",
        PROPERTY_STRING = 14 => "getApplicationPropertyString",
        SET_AUTO_LAUNCH = 17 => "setApplicationAutoLaunch",
        GET_AUTO_LAUNCH = 18 => "getApplicationAutoLaunch",
        CURRENT_SCENE_PROCESS_ID = 29 => "getCurrentSceneProcessId",
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Matrix34 {
    m: [[f32; 4]; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Pose {
    device_to_absolute: Matrix34,
    velocity: [f32; 3],
    angular_velocity: [f32; 3],
    tracking_result: i32,
    valid: bool,
    connected: bool,
}

#[repr(C)]
struct Texture {
    handle: *mut c_void,
    kind: i32,
    color_space: i32,
}

/// `VROverlayIntersectionParams_t`.
#[repr(C)]
struct IntersectionParams {
    source: [f32; 3],
    direction: [f32; 3],
    origin: i32,
}

/// `VROverlayIntersectionResults_t`.
#[repr(C)]
#[derive(Default)]
struct IntersectionResults {
    point: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    distance: f32,
}

/// `RenderModel_ComponentState_t`: two matrices and the properties.
#[repr(C)]
#[derive(Default)]
struct ComponentState {
    tracking_to_render_model: Matrix34,
    tracking_to_local: Matrix34,
    properties: u32,
}

fn mat4(m: &Matrix34) -> Mat4 {
    let mut out = crate::math::IDENTITY;
    for row in 0..3 {
        for column in 0..4 {
            out[row][column] = f64::from(m.m[row][column]);
        }
    }
    out
}

fn matrix(pose: &Mat34) -> Matrix34 {
    let mut m = Matrix34::default();
    for (row, values) in pose.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            m.m[row][column] = *value as f32;
        }
    }
    m
}

/// The real SteamVR.
///
/// The connection and the client library are the process's one ([`astarot_openvr_client`]): the
/// OCR capture holds them too, and closing the overlay's session leaves the OCR's connected.
#[derive(Debug, Default)]
pub struct OpenVr;

impl OpenVr {
    pub fn new() -> Self {
        Self
    }
}

impl Vr for OpenVr {
    fn runtime_running(&self) -> bool {
        crate::process::steamvr_running()
    }

    fn connect(&self) -> Result<Box<dyn Session>, VrError> {
        let lease = astarot_openvr_client::acquire().map_err(|error| VrError(error.to_string()))?;
        let table = |wanted: &FnTable| -> Result<*const *const c_void, VrError> {
            let name = format!("FnTable:{}", wanted.interface);
            lease.interface(&name).map_err(|error| VrError(format!("interface {name} error {error}")))
        };
        // A failure here drops the lease, which shuts OpenVR down only when nobody else holds it.
        let system = table(&system::TABLE)?;
        let overlay = table(&overlay::TABLE)?;
        // Only the clipboard reads the scene application; the overlays work without it.
        let applications = table(&applications::TABLE).unwrap_or(std::ptr::null());
        // Only the laser's tip needs the render models; without them it points from the
        // controller's body.
        let render_models = table(&render_models::TABLE).ok();
        Ok(Box::new(OpenVrSession {
            system, overlay, applications, render_models,
            #[cfg(windows)]
            textures: None,
            lease,
        }))
    }
}

struct OpenVrSession {
    system: *const *const c_void,
    overlay: *const *const c_void,
    /// `IVRApplications`; null when the runtime does not offer this version.
    applications: *const *const c_void,
    render_models: Option<*const *const c_void>,
    #[cfg(windows)]
    textures: Option<SessionTextures<d3d::Adapter, d3d::SharedTexture>>,
    /// The hold on the process's connection; released after the textures (field order).
    lease: astarot_openvr_client::Lease,
}

// The tables are used from one thread at a time, behind the engine's lock.
unsafe impl Send for OpenVrSession {}

macro_rules! call {
    ($table:expr, $index:expr, fn($($arg:ty),*) -> $ret:ty, $($value:expr),*) => {{
        let f: unsafe extern "system" fn($($arg),*) -> $ret = unsafe { std::mem::transmute(*$table.add($index)) };
        unsafe { f($($value),*) }
    }};
}

/// Keep the adapter and all textures on it for exactly one OpenVR session. A new
/// connection starts empty even when DXGI assigns the same index to a different GPU.
#[cfg(any(windows, test))]
struct SessionTextures<A, T> {
    adapter: A,
    slots: [Option<T>; 2],
    captions: std::collections::HashMap<Handle, T>,
}

#[cfg(any(windows, test))]
impl<A, T> SessionTextures<A, T> {
    fn get(
        cache: &mut Option<Self>, system: *const *const c_void, enumerate: impl FnOnce(u32) -> Result<A, VrError>,
    ) -> Result<&mut Self, VrError> {
        if let Some(textures) = cache {
            return Ok(textures);
        }
        let mut index = -1;
        call!(system, system::DXGI_OUTPUT_INFO, fn(*mut i32) -> (), &mut index);
        let index = u32::try_from(index).map_err(|_| VrError(format!("SteamVR returned no DXGI adapter (index {index})")))?;
        Ok(cache.insert(Self {
            adapter: enumerate(index)?,
            slots: [None, None],
            captions: Default::default(),
        }))
    }
}

#[cfg(any(windows, test))]
fn fits_frame(size: (u32, u32), width: u32, height: u32) -> bool {
    size.0 >= width && size.1 >= height
}

impl OpenVrSession {
    /// `IVRApplications`, for the calls on SteamVR's list of applications.
    fn applications_table(&self) -> Result<*const *const c_void, ApplicationError> {
        if self.applications.is_null() { Err(ApplicationError::UNAVAILABLE) } else { Ok(self.applications) }
    }

    fn check(&self, error: i32, what: &str) -> Result<(), VrError> {
        if error == 0 { Ok(()) } else { Err(VrError(format!("{what}: VROverlayError {error}"))) }
    }

    /// The raw `VRControllerState_t` (8-byte aligned for the 64-bit fields).
    fn controller_bytes(&mut self, device: Device) -> Option<[u64; 8]> {
        if device == INVALID_DEVICE {
            return None;
        }
        let mut state = [0u64; 8];
        let ok = call!(self.system, system::CONTROLLER_STATE, fn(u32, *mut u64, u32) -> bool,
            device, state.as_mut_ptr(), CONTROLLER_STATE_SIZE as u32);
        ok.then_some(state)
    }
}

fn controller_state_of(raw: &[u64; 8]) -> ControllerState {
    let bytes: Vec<u8> = raw.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let u64_at = |i: usize| u64::from_ne_bytes(bytes[i..i + 8].try_into().expect("8 bytes"));
    let f32_at = |i: usize| f32::from_ne_bytes(bytes[i..i + 4].try_into().expect("4 bytes"));
    ControllerState {
        pressed: u64_at(CONTROLLER_PRESSED_AT),
        axis: (f64::from(f32_at(CONTROLLER_AXIS_AT)), f64::from(f32_at(CONTROLLER_AXIS_AT + 4))),
    }
}

impl Session for OpenVrSession {
    fn create_overlay(&mut self, key: &str, name: &str) -> Result<Handle, VrError> {
        let (key, name) = (CString::new(key).unwrap(), CString::new(name).unwrap());
        let mut handle: u64 = 0;
        let error = call!(self.overlay, overlay::CREATE, fn(*const c_char, *const c_char, *mut u64) -> i32, key.as_ptr(), name.as_ptr(), &mut handle);
        self.check(error, "createOverlay")?;
        Ok(handle)
    }

    fn destroy_overlay(&mut self, handle: Handle) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::DESTROY, fn(u64) -> i32, handle);
        self.check(error, "destroyOverlay")?;
        #[cfg(windows)]
        if let Some(textures) = &mut self.textures {
            textures.captions.remove(&handle);
        }
        Ok(())
    }

    fn set_raw(&mut self, handle: Handle, rgba: &[u8], width: u32, height: u32) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SET_RAW, fn(u64, *mut c_void, u32, u32, u32) -> i32,
            handle, rgba.as_ptr() as *mut c_void, width, height, 4);
        self.check(error, "setOverlayRaw")
    }

    #[cfg(windows)]
    fn set_caption(&mut self, handle: Handle, rgba: &[u8], width: u32, height: u32) -> Result<(), VrError> {
        let size = (width, height);
        let bgra = caption_bgra(rgba, width, height)?;
        let textures = SessionTextures::get(&mut self.textures, self.system, d3d::adapter)?;
        let held = textures.captions.get(&handle);
        let replacement = match held {
            Some(previous) if previous.size == size => None,
            Some(previous) => Some(previous.resized(size)?),
            None => Some(d3d::SharedTexture::new(size, &textures.adapter)?),
        };
        let shared = replacement.as_ref().or(held).expect("created or retained");
        shared.upload_caption(&bgra)?;
        // OpenVR borrows the ID3D11Texture2D pointer. Keep the old COM reference until
        // SteamVR has accepted the new size, including the transparent 1x1 clear.
        let texture = Texture { handle: shared.raw(), kind: TEXTURE_DIRECTX, color_space: COLOR_SPACE_AUTO };
        let error = call!(self.overlay, overlay::SET_TEXTURE, fn(u64, *const Texture) -> i32, handle, &texture);
        self.check(error, "setOverlayTexture (caption)")?;
        if let Some(new) = replacement {
            self.textures.as_mut().expect("initialized").captions.insert(handle, new);
        }
        Ok(())
    }

    fn set_shared_texture(&mut self, slot: TextureSlot, overlays: &[Handle], bgra: &[u8], width: u32, height: u32, texture: (u32, u32))
    -> Result<(u32, u32), VrError> {
        #[cfg(windows)]
        {
            let size = (texture.0.max(width), texture.1.max(height));
            let textures = SessionTextures::get(&mut self.textures, self.system, d3d::adapter)?;
            let held = &mut textures.slots[slot as usize];
            if held.as_ref().is_none_or(|t| !fits_frame(t.size, width, height)) {
                *held = Some(d3d::SharedTexture::new(size, &textures.adapter)?);
            }
            let shared = held.as_ref().expect("made above");
            shared.upload(bgra, width, height)?;
            let size = shared.size;
            let texture = Texture { handle: shared.raw(), kind: TEXTURE_DIRECTX, color_space: COLOR_SPACE_AUTO };
            for handle in overlays {
                let error = call!(self.overlay, overlay::SET_TEXTURE, fn(u64, *const Texture) -> i32, *handle, &texture);
                self.check(error, "setOverlayTexture")?;
            }
            Ok(size)
        }
        #[cfg(not(windows))]
        {
            // No GPU texture here yet: the picture goes to each overlay as raw pixels.
            let _ = (slot, texture, TEXTURE_DIRECTX, COLOR_SPACE_AUTO);
            let mut rgba = bgra[..(width * height * 4) as usize].to_vec();
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            for handle in overlays {
                self.set_raw(*handle, &rgba, width, height)?;
            }
            Ok((width, height))
        }
    }

    fn set_alpha(&mut self, handle: Handle, alpha: f32) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SET_ALPHA, fn(u64, f32) -> i32, handle, alpha);
        self.check(error, "setOverlayAlpha")
    }

    fn set_color(&mut self, handle: Handle, rgb: [f32; 3]) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SET_COLOR, fn(u64, f32, f32, f32) -> i32, handle, rgb[0], rgb[1], rgb[2]);
        self.check(error, "setOverlayColor")
    }

    fn set_width(&mut self, handle: Handle, metres: f32) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SET_WIDTH, fn(u64, f32) -> i32, handle, metres);
        self.check(error, "setOverlayWidthInMeters")
    }

    fn set_sort_order(&mut self, handle: Handle, order: u32) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SET_SORT_ORDER, fn(u64, u32) -> i32, handle, order);
        self.check(error, "setOverlaySortOrder")
    }

    fn set_texture_bounds(&mut self, handle: Handle, bounds: [f32; 4]) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SET_TEXTURE_BOUNDS, fn(u64, *const [f32; 4]) -> i32, handle, &bounds);
        self.check(error, "setOverlayTextureBounds")
    }

    fn set_transform_absolute(&mut self, handle: Handle, pose: &Mat34) -> Result<(), VrError> {
        let m = matrix(pose);
        let error = call!(self.overlay, overlay::SET_TRANSFORM_ABSOLUTE, fn(u64, i32, *const Matrix34) -> i32, handle, UNIVERSE_STANDING, &m);
        self.check(error, "setOverlayTransformAbsolute")
    }

    fn set_transform_relative(&mut self, handle: Handle, device: Device, pose: &Mat34) -> Result<(), VrError> {
        let m = matrix(pose);
        let error = call!(self.overlay, overlay::SET_TRANSFORM_RELATIVE, fn(u64, u32, *const Matrix34) -> i32, handle, device, &m);
        self.check(error, "setOverlayTransformTrackedDeviceRelative")
    }

    fn show(&mut self, handle: Handle) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::SHOW, fn(u64) -> i32, handle);
        self.check(error, "showOverlay")
    }

    fn hide(&mut self, handle: Handle) -> Result<(), VrError> {
        let error = call!(self.overlay, overlay::HIDE, fn(u64) -> i32, handle);
        self.check(error, "hideOverlay")
    }

    fn quit_requested(&mut self) -> bool {
        let mut event = [0u8; 64];
        let mut quit = false;
        for _ in 0..256 {
            let more = call!(self.system, system::POLL_NEXT_EVENT, fn(*mut u8, u32) -> bool, event.as_mut_ptr(), EVENT_SIZE as u32);
            if !more {
                break;
            }
            if u32::from_ne_bytes([event[0], event[1], event[2], event[3]]) == EVENT_QUIT {
                quit = true;
            }
        }
        if quit {
            // The OCR capture lets go too, so the next connection is a fresh one.
            self.lease.end_connection();
        }
        quit
    }

    fn hand(&mut self, hand: Hand) -> Device {
        let role = if hand == Hand::Left { ROLE_LEFT } else { ROLE_RIGHT };
        call!(self.system, system::INDEX_FOR_CONTROLLER_ROLE, fn(i32) -> u32, role)
    }

    fn connected(&mut self, device: Device) -> bool {
        if device == INVALID_DEVICE {
            return false;
        }
        call!(self.system, system::IS_CONNECTED, fn(u32) -> bool, device)
    }

    fn poses(&mut self) -> Vec<Option<Mat4>> {
        let mut poses = [Pose::default(); MAX_DEVICES];
        call!(self.system, system::DEVICE_TO_ABSOLUTE_TRACKING_POSE, fn(i32, f32, *mut Pose, u32) -> (),
            UNIVERSE_STANDING, 0.0, poses.as_mut_ptr(), MAX_DEVICES as u32);
        poses
            .iter()
            .map(|pose| {
                pose.valid.then(|| {
                    let m = pose.device_to_absolute.m;
                    let mut out = crate::math::IDENTITY;
                    for row in 0..3 {
                        for column in 0..4 {
                            out[row][column] = f64::from(m[row][column]);
                        }
                    }
                    out
                })
            })
            .collect()
    }

    fn headset_worn(&mut self) -> bool {
        let level = call!(self.system, system::ACTIVITY_LEVEL, fn(u32) -> i32, HMD);
        WORN_LEVELS.contains(&level)
    }

    fn scene_application(&mut self) -> Result<Option<SceneApp>, VrError> {
        if self.applications.is_null() {
            return Err(VrError("IVRApplications unavailable".into()));
        }
        let process_id = call!(self.applications, applications::CURRENT_SCENE_PROCESS_ID, fn() -> u32,);
        if process_id == 0 {
            return Ok(None);
        }
        let Some(key) = application_key(self.applications, process_id)? else { return Ok(None) };
        let name = property_string(self.applications, &key, PROPERTY_NAME)
            .map_err(|error| VrError(format!("getApplicationPropertyString: VRApplicationError {error}")))?;
        Ok(Some(SceneApp { key: key.to_string_lossy().into_owned(), name, process_id }))
    }

    fn controller_state(&mut self, device: Device) -> Option<ControllerState> {
        self.controller_bytes(device).map(|raw| controller_state_of(&raw))
    }

    fn intersect(&mut self, handle: Handle, source: Vec3, direction: Vec3) -> Option<Intersection> {
        let params = IntersectionParams {
            source: source.map(|v| v as f32),
            direction: direction.map(|v| v as f32),
            origin: UNIVERSE_STANDING,
        };
        let mut results = IntersectionResults::default();
        let hit = call!(self.overlay, overlay::COMPUTE_INTERSECTION, fn(u64, *const IntersectionParams, *mut IntersectionResults) -> bool,
            handle, &params, &mut results);
        hit.then(|| Intersection {
            point: results.point.map(f64::from),
            normal: results.normal.map(f64::from),
            uv: (f64::from(results.uv[0]), f64::from(results.uv[1])),
            distance: f64::from(results.distance),
        })
    }

    fn tip_offset(&mut self, device: Device) -> Option<Mat4> {
        let render_models = self.render_models?;
        let name = render_model_name(self.system, device)?;
        let state = self.controller_bytes(device)?;
        let tip = CString::new("tip").expect("no NUL");
        let mode = [0u8; 4]; // RenderModel_ControllerMode_State_t { bScrollWheelVisible: false }
        let mut component = ComponentState::default();
        let found = call!(render_models, render_models::COMPONENT_STATE, fn(*const c_char, *const c_char, *const u64, *const u8, *mut ComponentState) -> bool,
            name.as_ptr(), tip.as_ptr(), state.as_ptr(), mode.as_ptr(), &mut component);
        let _ = component.tracking_to_render_model;
        let _ = component.properties;
        found.then(|| mat4(&component.tracking_to_local))
    }

    fn add_application_manifest(&mut self, manifest: &Path) -> Result<(), ApplicationError> {
        let table = self.applications_table()?;
        let path = c_path(manifest)?;
        let error = call!(table, applications::ADD_MANIFEST, fn(*const c_char, bool) -> i32, path.as_ptr(), false);
        application_result(error)
    }

    fn remove_application_manifest(&mut self, manifest: &Path) -> Result<(), ApplicationError> {
        let table = self.applications_table()?;
        let path = c_path(manifest)?;
        let error = call!(table, applications::REMOVE_MANIFEST, fn(*const c_char) -> i32, path.as_ptr());
        application_result(error)
    }

    fn application_binary(&mut self, key: &str) -> Result<Option<String>, ApplicationError> {
        let table = self.applications_table()?;
        let key = CString::new(key).map_err(|_| ApplicationError::INVALID_PARAMETER)?;
        let installed = call!(table, applications::IS_INSTALLED, fn(*const c_char) -> bool, key.as_ptr());
        if !installed {
            return Ok(None);
        }
        match property_string(table, &key, PROPERTY_BINARY_PATH) {
            Ok(binary) => Ok(Some(binary)),
            // Installed, with no binary to start (another launch type).
            Err(PROPERTY_NOT_SET) => Ok(Some(String::new())),
            Err(error) => Err(ApplicationError(error)),
        }
    }

    fn set_auto_launch(&mut self, key: &str, on: bool) -> Result<(), ApplicationError> {
        let table = self.applications_table()?;
        let key = CString::new(key).map_err(|_| ApplicationError::INVALID_PARAMETER)?;
        let error = call!(table, applications::SET_AUTO_LAUNCH, fn(*const c_char, bool) -> i32, key.as_ptr(), on);
        application_result(error)
    }

    fn auto_launch(&mut self, key: &str) -> Result<bool, ApplicationError> {
        let table = self.applications_table()?;
        let key = CString::new(key).map_err(|_| ApplicationError::INVALID_PARAMETER)?;
        Ok(call!(table, applications::GET_AUTO_LAUNCH, fn(*const c_char) -> bool, key.as_ptr()))
    }
}

/// The application key of the process `process_id` (`GetApplicationKeyByProcessId`); `None` for a
/// process SteamVR has no manifest for, an error for a key that does not end within its
/// `k_unMaxApplicationKeyLength` bytes.
fn application_key(applications: *const *const c_void, process_id: u32) -> Result<Option<CString>, VrError> {
    let mut key = StringBuffer::new(MAX_APPLICATION_KEY);
    let error = call!(applications, applications::KEY_BY_PROCESS_ID, fn(u32, *mut c_char, u32) -> i32,
        process_id, key.as_mut_ptr(), key.size());
    if error != 0 {
        return Ok(None);
    }
    let key = key.c_str().ok_or_else(|| VrError("getApplicationKeyByProcessId: the key does not end within its buffer".into()))?;
    Ok(Some(key.to_owned()))
}

/// A device's render model name (`GetStringTrackedDeviceProperty`), to hand back to the runtime:
/// `None` when it refuses, gives an empty name, or gives one that does not end within the buffer.
fn render_model_name(system: *const *const c_void, device: Device) -> Option<CString> {
    let mut name = StringBuffer::new(RENDER_MODEL_NAME_SIZE);
    let mut error = 0i32;
    let length = call!(system, system::STRING_PROPERTY, fn(u32, i32, *mut c_char, u32, *mut i32) -> u32,
        device, PROP_RENDER_MODEL_NAME, name.as_mut_ptr(), name.size(), &mut error);
    if error != 0 || length <= 1 || length > name.size() {
        return None;
    }
    name.c_str().map(CStr::to_owned)
}

/// A path as OpenVR takes it: UTF-8, without NUL.
fn c_path(path: &Path) -> Result<CString, ApplicationError> {
    let text = path.to_str().ok_or(ApplicationError::INVALID_PARAMETER)?;
    CString::new(text).map_err(|_| ApplicationError::INVALID_PARAMETER)
}

fn application_result(error: i32) -> Result<(), ApplicationError> {
    if error == 0 { Ok(()) } else { Err(ApplicationError(error)) }
}

/// A string property of the application `key` (`GetApplicationPropertyString`), with a buffer
/// as large as SteamVR asks for (up to [`MAX_PROPERTY_SIZE`]); the `EVRApplicationError` when it
/// refuses. A value that does not end within the buffer is cut at its end.
fn property_string(applications: *const *const c_void, key: &CStr, property: i32) -> Result<String, i32> {
    let mut value = StringBuffer::new(256);
    loop {
        let mut error = 0i32;
        let needed = call!(applications, applications::PROPERTY_STRING,
            fn(*const c_char, i32, *mut c_char, u32, *mut i32) -> u32,
            key.as_ptr(), property, value.as_mut_ptr(), value.size(), &mut error);
        if needed > value.size() && (value.size() as usize) < MAX_PROPERTY_SIZE {
            value.resize((needed as usize).min(MAX_PROPERTY_SIZE));
            continue;
        }
        if error != 0 {
            return Err(error);
        }
        return Ok(value.text());
    }
}

#[allow(dead_code)]
fn error_name(text: *const c_char) -> String {
    if text.is_null() { String::new() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() }
}

#[cfg(any(windows, test))]
fn caption_bgra(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, VrError> {
    let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(4));
    if rgba.is_empty() || bytes.map(|n| n as usize) != Some(rgba.len()) {
        return Err(VrError("invalid subtitle image size".into()));
    }
    let mut bgra = rgba.to_vec();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(bgra)
}

#[cfg(windows)]
mod d3d {
    use super::VrError;
    use std::ffi::c_void;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory, IDXGIFactory};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_RESOURCE_MISC_SHARED, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice,
        ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::core::Interface;

    /// A shared BGRA texture. The panel reserves its largest layout, captions use exact sizes.
    pub struct SharedTexture {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        texture: ID3D11Texture2D,
        pub size: (u32, u32),
    }

    pub use windows::Win32::Graphics::Dxgi::IDXGIAdapter as Adapter;

    pub fn adapter(index: u32) -> Result<Adapter, VrError> {
        let factory: IDXGIFactory = unsafe { CreateDXGIFactory() }.map_err(|e| VrError(format!("CreateDXGIFactory: {e}")))?;
        unsafe { factory.EnumAdapters(index) }.map_err(|e| VrError(format!("EnumAdapters({index}): {e}")))
    }

    impl SharedTexture {
        pub fn new(size: (u32, u32), adapter: &Adapter) -> Result<Self, VrError> {
            let fail = |what: &str| VrError(format!("d3d11 {what}"));
            let mut device = None;
            let mut context = None;
            unsafe {
                D3D11CreateDevice(adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None,
                    D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))
                    .map_err(|e| VrError(format!("D3D11CreateDevice: {e}")))?;
            }
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.ok_or_else(|| fail("device"))?, context.ok_or_else(|| fail("context"))?);
            Self::allocate(device, context, size)
        }

        pub fn resized(&self, size: (u32, u32)) -> Result<Self, VrError> {
            Self::allocate(self.device.clone(), self.context.clone(), size)
        }

        fn allocate(device: ID3D11Device, context: ID3D11DeviceContext, size: (u32, u32)) -> Result<Self, VrError> {
            let description = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
            };
            let mut texture = None;
            unsafe { device.CreateTexture2D(&description, None, Some(&mut texture)) }.map_err(|e| VrError(format!("CreateTexture2D {size:?}: {e}")))?;
            let texture = texture.ok_or_else(|| VrError("D3D11 returned no texture".into()))?;
            Ok(Self { device, context, texture, size })
        }

        pub fn upload_caption(&self, bgra: &[u8]) -> Result<(), VrError> {
            self.upload(bgra, self.size.0, self.size.1)?;
            // UpdateSubresource and Flush do not return a status.
            unsafe { self.device.GetDeviceRemovedReason() }.map_err(|e| VrError(format!("D3D11 caption device lost: {e}")))
        }

        pub fn upload(&self, bgra: &[u8], width: u32, height: u32) -> Result<(), VrError> {
            if bgra.len() < (width * height * 4) as usize {
                return Err(VrError("d3d11 short picture".into()));
            }
            let area = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: height, back: 1 };
            unsafe {
                self.context.UpdateSubresource(&self.texture, 0, Some(&area), bgra.as_ptr() as *const c_void, width * 4, 0);
                self.context.Flush();
            }
            Ok(())
        }

        pub fn raw(&self) -> *mut c_void {
            self.texture.as_raw()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn second_adapter(index: *mut i32) {
        unsafe { *index = 1 };
    }

    #[test]
    fn zero_is_a_valid_explicit_adapter_index() {
        unsafe extern "system" fn first_adapter(index: *mut i32) {
            unsafe { *index = 0 };
        }
        let table = table_with(system::DXGI_OUTPUT_INFO, first_adapter as *const c_void);
        let mut cache = None::<SessionTextures<u32, ()>>;
        assert_eq!(SessionTextures::get(&mut cache, table.as_ptr(), Ok).unwrap().adapter, 0);
    }

    #[test]
    fn missing_adapter_and_enumeration_failure_leave_the_session_ready_to_retry() {
        unsafe extern "system" fn no_adapter(_: *mut i32) {}
        let missing = table_with(system::DXGI_OUTPUT_INFO, no_adapter as *const c_void);
        let mut cache = None::<SessionTextures<u32, ()>>;
        let error = SessionTextures::get(&mut cache, missing.as_ptr(), |_| panic!("no default GPU")).err().unwrap();
        assert!(error.0.contains("index -1"));
        let table = table_with(system::DXGI_OUTPUT_INFO, second_adapter as *const c_void);
        let error = SessionTextures::get(&mut cache, table.as_ptr(), |i| Err(VrError(format!("EnumAdapters({i})")))).err().unwrap();
        assert_eq!(error.0, "EnumAdapters(1)");
        assert!(cache.is_none());
        assert_eq!(SessionTextures::get(&mut cache, table.as_ptr(), Ok).unwrap().adapter, 1);
    }

    #[test]
    fn reconnect_discards_all_textures_even_when_the_adapter_index_is_unchanged() {
        let table = table_with(system::DXGI_OUTPUT_INFO, second_adapter as *const c_void);
        let mut cache = None;
        let first = SessionTextures::get(&mut cache, table.as_ptr(), |_| Ok("GPU A")).unwrap();
        first.slots[TextureSlot::Page as usize] = Some("page");
        first.slots[TextureSlot::Ghost as usize] = Some("ghost");
        first.captions.insert(42, "caption");
        let same = SessionTextures::get(&mut cache, table.as_ptr(), |_| panic!("already selected")).unwrap();
        assert_eq!(same.adapter, "GPU A");
        assert_eq!(same.slots, [Some("page"), Some("ghost")]);
        assert_eq!(same.captions[&42], "caption");

        let mut next = None::<SessionTextures<_, &str>>;
        let fresh = SessionTextures::get(&mut next, table.as_ptr(), |_| Ok("GPU B")).unwrap();
        assert_eq!(fresh.adapter, "GPU B");
        assert_eq!(fresh.slots, [None, None]);
        assert!(fresh.captions.is_empty());
    }

    #[test]
    fn page_and_ghost_can_reuse_only_a_texture_that_fits_both_dimensions() {
        assert!(fits_frame((8, 5), 8, 5));
        assert!(fits_frame((8, 5), 7, 4));
        assert!(!fits_frame((8, 5), 9, 4));
        assert!(!fits_frame((8, 5), 7, 6));
    }

    #[test]
    fn captions_keep_alpha_and_reject_invalid_buffers_before_upload() {
        let pixels = [10, 20, 30, 40, 50, 60, 70, 0];
        assert_eq!(caption_bgra(&pixels, 2, 1).unwrap(), [30, 20, 10, 40, 70, 60, 50, 0]);
        assert!(caption_bgra(&pixels, 2, 2).is_err());
        assert!(caption_bgra(&[], 0, 1).is_err());
        assert!(caption_bgra(&pixels, u32::MAX, 2).is_err());
    }

    /// The names of `interface`'s functions in table order, from pyopenvr 2.12.1401.
    fn reference(interface: &str) -> Vec<String> {
        let tables: serde_json::Value = serde_json::from_str(astarot_openvr_client::REFERENCE_FN_TABLES).unwrap();
        let names = tables["tables"][interface]
            .as_array()
            .unwrap_or_else(|| panic!("no {interface} in the reference: add it to native/openvr-client/reference/dump_reference.py"));
        names.iter().map(|name| name.as_str().unwrap().to_owned()).collect()
    }

    /// A function table with only `function` at `index`, as the runtime's tables are called.
    fn table_with(index: usize, function: *const c_void) -> Vec<*const c_void> {
        let mut table = vec![std::ptr::null(); index + 1];
        table[index] = function;
        table
    }

    /// `getApplicationPropertyString` that asks for 300 bytes, then fills all of them with no NUL.
    unsafe extern "system" fn property_not_ended(_: *const c_char, _: i32, value: *mut c_char, size: u32, error: *mut i32) -> u32 {
        unsafe {
            *error = 0;
            if size >= 300 {
                std::ptr::write_bytes(value.cast::<u8>(), b'a', size as usize);
            }
        }
        300
    }

    /// One that asks for more than any buffer and fills what it is given.
    unsafe extern "system" fn property_too_long(_: *const c_char, _: i32, value: *mut c_char, size: u32, error: *mut i32) -> u32 {
        unsafe {
            *error = 0;
            std::ptr::write_bytes(value.cast::<u8>(), b'b', size as usize);
        }
        u32::MAX
    }

    /// One that refuses (`VRApplicationError_PropertyNotSet`).
    unsafe extern "system" fn property_not_set(_: *const c_char, _: i32, _: *mut c_char, _: u32, error: *mut i32) -> u32 {
        unsafe { *error = PROPERTY_NOT_SET };
        0
    }

    #[test]
    fn a_property_is_read_only_within_the_buffer_the_runtime_was_given() {
        let key = c"steam.app.438100";
        let read = |function: *const c_void| property_string(table_with(applications::PROPERTY_STRING, function).as_ptr(), key, PROPERTY_NAME);
        assert_eq!(read(property_not_ended as *const c_void), Ok("a".repeat(300)), "grown once, cut at its end");
        assert_eq!(read(property_too_long as *const c_void).map(|value| value.len()), Ok(MAX_PROPERTY_SIZE), "never larger than the cap");
        assert_eq!(read(property_not_set as *const c_void), Err(PROPERTY_NOT_SET));
    }

    /// Writes `text` at the start of `value` when it fits in `size`, as the runtime would.
    unsafe fn write(text: &[u8], value: *mut c_char, size: u32) {
        if text.len() <= size as usize {
            unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), value.cast::<u8>(), text.len()) };
        }
    }

    /// `getApplicationKeyByProcessId`: process 1 has a key, 2 has none, 3 fills the whole buffer.
    unsafe extern "system" fn key_of(process_id: u32, value: *mut c_char, size: u32) -> i32 {
        match process_id {
            1 => unsafe { write(b"steam.app.438100\0", value, size) },
            2 => return 1, // a refusal: SteamVR knows no manifest for it
            _ => unsafe { std::ptr::write_bytes(value.cast::<u8>(), b'k', size as usize) },
        }
        0
    }

    #[test]
    fn a_scene_key_is_read_only_when_it_ends_within_its_buffer() {
        let table = table_with(applications::KEY_BY_PROCESS_ID, key_of as *const c_void);
        assert_eq!(application_key(table.as_ptr(), 1).unwrap(), Some(c"steam.app.438100".to_owned()));
        assert_eq!(application_key(table.as_ptr(), 2).unwrap(), None, "a process without a manifest");
        assert!(application_key(table.as_ptr(), 3).is_err(), "no NUL within the 128 bytes");
    }

    /// `getStringTrackedDeviceProperty` for the render model name, by device: 1 a name, 2 a
    /// refusal, 3 an empty name, 4 a length past the buffer, 5 a full buffer with no NUL, 6 a name
    /// that fills the buffer up to its NUL.
    unsafe extern "system" fn model_name_of(device: u32, _: i32, value: *mut c_char, size: u32, error: *mut i32) -> u32 {
        unsafe { *error = 0 };
        match device {
            6 => {
                unsafe {
                    std::ptr::write_bytes(value.cast::<u8>(), b'm', size as usize - 1);
                    *value.add(size as usize - 1) = 0;
                }
                size
            }
            1 => {
                unsafe { write(b"oculus_quest2_controller_left\0", value, size) };
                30
            }
            2 => {
                unsafe { *error = 1 };
                0
            }
            3 => {
                unsafe { write(b"\0", value, size) };
                1
            }
            4 => size + 1,
            _ => {
                unsafe { std::ptr::write_bytes(value.cast::<u8>(), b'm', size as usize) };
                size
            }
        }
    }

    #[test]
    fn a_render_model_name_is_handed_back_only_when_it_ends_within_its_buffer() {
        let table = table_with(system::STRING_PROPERTY, model_name_of as *const c_void);
        assert_eq!(render_model_name(table.as_ptr(), 1), Some(c"oculus_quest2_controller_left".to_owned()));
        let full = render_model_name(table.as_ptr(), 6).expect("a name as long as the buffer holds");
        assert_eq!(full.as_bytes().len(), RENDER_MODEL_NAME_SIZE - 1);
        for device in [2, 3, 4, 5] {
            assert_eq!(render_model_name(table.as_ptr(), device), None, "device {device}");
        }
    }

    #[test]
    fn every_position_called_holds_the_function_meant() {
        for table in [system::TABLE, overlay::TABLE, applications::TABLE, render_models::TABLE] {
            let wrong = table.mismatches(&reference(table.interface));
            assert!(wrong.is_empty(), "{wrong:#?}");
        }
    }
}
