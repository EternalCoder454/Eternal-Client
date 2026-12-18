//! Eternal: microphone capture through OpenAL's capture API (the same
//! library playback uses, so it works wherever OpenAL Soft does: PipeWire,
//! Pulse and ALSA on Linux, WASAPI on Windows), and device listing.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

use libloading::Library;
use pomme_voice::source::AudioSource;

const ALC_CAPTURE_DEVICE_SPECIFIER: c_int = 0x310;
const ALC_CAPTURE_SAMPLES: c_int = 0x312;
/// `ALC_EXT_disconnect`.
const ALC_CONNECTED: c_int = 0x313;
const ALC_ALL_DEVICES_SPECIFIER: c_int = 0x1013;
const ALC_DEVICE_SPECIFIER: c_int = 0x1005;
const AL_FORMAT_MONO16: c_int = 0x1101;

type Device = c_void;

struct Api {
    _library: Library,
    get_string: unsafe extern "C" fn(*mut Device, c_int) -> *const c_char,
    is_extension_present: unsafe extern "C" fn(*mut Device, *const c_char) -> c_char,
    open: unsafe extern "C" fn(*const c_char, u32, c_int, c_int) -> *mut Device,
    close: unsafe extern "C" fn(*mut Device) -> c_char,
    start: unsafe extern "C" fn(*mut Device),
    stop: unsafe extern "C" fn(*mut Device),
    samples: unsafe extern "C" fn(*mut Device, *mut c_void, c_int),
    get_integerv: unsafe extern "C" fn(*mut Device, c_int, c_int, *mut c_int),
}

impl Api {
    fn load() -> Result<Self, String> {
        let library = super::openal::open_library()?;
        macro_rules! sym {
            ($n:literal, $t:ty) => {
                // SAFETY: OpenAL Soft's ALC entry points have these C
                // signatures; the library is kept in `_library`.
                *unsafe { library.get::<$t>(concat!($n, "\0").as_bytes()) }
                    .map_err(|e| format!(concat!($n, ": {}"), e))?
            };
        }
        Ok(Self {
            get_string: sym!(
                "alcGetString",
                unsafe extern "C" fn(*mut Device, c_int) -> *const c_char
            ),
            is_extension_present: sym!(
                "alcIsExtensionPresent",
                unsafe extern "C" fn(*mut Device, *const c_char) -> c_char
            ),
            open: sym!(
                "alcCaptureOpenDevice",
                unsafe extern "C" fn(*const c_char, u32, c_int, c_int) -> *mut Device
            ),
            close: sym!(
                "alcCaptureCloseDevice",
                unsafe extern "C" fn(*mut Device) -> c_char
            ),
            start: sym!("alcCaptureStart", unsafe extern "C" fn(*mut Device)),
            stop: sym!("alcCaptureStop", unsafe extern "C" fn(*mut Device)),
            samples: sym!(
                "alcCaptureSamples",
                unsafe extern "C" fn(*mut Device, *mut c_void, c_int)
            ),
            get_integerv: sym!(
                "alcGetIntegerv",
                unsafe extern "C" fn(*mut Device, c_int, c_int, *mut c_int)
            ),
            _library: library,
        })
    }

    /// A NUL-separated, double-NUL-terminated device list.
    fn list(&self, param: c_int) -> Vec<String> {
        // SAFETY: a null device asks for the global enumeration string.
        let mut p = unsafe { (self.get_string)(std::ptr::null_mut(), param) };
        let mut out = Vec::new();
        while !p.is_null() {
            // SAFETY: OpenAL returns NUL-terminated strings in the list.
            let s = unsafe { CStr::from_ptr(p) };
            if s.to_bytes().is_empty() {
                break;
            }
            out.push(s.to_string_lossy().into_owned());
            // SAFETY: the list ends with an empty string, so the next entry
            // starts right after this one's terminator.
            p = unsafe { p.add(s.to_bytes().len() + 1) };
        }
        out
    }
}

/// Capture devices OpenAL can open.
pub fn input_devices() -> Vec<String> {
    Api::load()
        .map(|api| api.list(ALC_CAPTURE_DEVICE_SPECIFIER))
        .unwrap_or_default()
}

/// Playback devices OpenAL can open.
pub fn output_devices() -> Vec<String> {
    let Ok(api) = Api::load() else {
        return Vec::new();
    };
    // SAFETY: a null device and a NUL-terminated extension name.
    let all = unsafe {
        (api.is_extension_present)(std::ptr::null_mut(), c"ALC_ENUMERATE_ALL_EXT".as_ptr())
    } != 0;
    api.list(if all {
        ALC_ALL_DEVICES_SPECIFIER
    } else {
        ALC_DEVICE_SPECIFIER
    })
}

/// A capture device streaming 48 kHz mono samples.
pub struct OpenAlCapture {
    api: Api,
    device: *mut Device,
}

// SAFETY: the capture device is only touched through `&mut self`, from the
// one capture thread that owns it.
unsafe impl Send for OpenAlCapture {}

impl OpenAlCapture {
    /// Opens `name`, or the default capture device when empty.
    pub fn open(name: &str) -> Result<Self, String> {
        let api = Api::load()?;
        let cname = (!name.is_empty())
            .then(|| CString::new(name).map_err(|e| e.to_string()))
            .transpose()?;
        // SAFETY: a null or NUL-terminated name, and plain integer arguments.
        // A second of buffer rides out a slow reader.
        let device = unsafe {
            (api.open)(
                cname.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                pomme_voice::SAMPLE_RATE,
                AL_FORMAT_MONO16,
                pomme_voice::SAMPLE_RATE as c_int,
            )
        };
        if device.is_null() {
            return Err("no microphone could be opened".to_owned());
        }
        // SAFETY: `device` is a live capture device.
        unsafe { (api.start)(device) };
        Ok(Self { api, device })
    }
}

impl AudioSource for OpenAlCapture {
    fn connected(&self) -> bool {
        let mut connected: c_int = 1;
        // SAFETY: `device` is live and `connected` is one int; a library
        // without ALC_EXT_disconnect leaves it at 1.
        unsafe { (self.api.get_integerv)(self.device, ALC_CONNECTED, 1, &mut connected) };
        connected != 0
    }

    fn read(&mut self, out: &mut [i16]) -> usize {
        let mut available: c_int = 0;
        // SAFETY: `device` is live and `available` is one int.
        unsafe { (self.api.get_integerv)(self.device, ALC_CAPTURE_SAMPLES, 1, &mut available) };
        let n = (available.max(0) as usize).min(out.len());
        if n > 0 {
            // SAFETY: `out` has room for `n` 16-bit samples.
            unsafe { (self.api.samples)(self.device, out.as_mut_ptr().cast(), n as c_int) };
        }
        n
    }
}

impl Drop for OpenAlCapture {
    fn drop(&mut self) {
        // SAFETY: `device` was opened by `open` and is closed once.
        unsafe {
            (self.api.stop)(self.device);
            (self.api.close)(self.device);
        }
    }
}
