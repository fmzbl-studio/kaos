//! A system library, opened while running: how Kaos uses what the operating
//! system already has — its audio, its speech engines — without a crate and
//! without linking anything at build time. A machine without the library
//! still builds and runs Kaos; the feature that wanted it says why it cannot.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// An opened library. It stays loaded for the life of the process.
pub struct Library(*mut c_void);

// The handle is only used to look symbols up.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

impl Library {
    /// The first of `names` that opens.
    ///
    /// # Errors
    ///
    /// The loader's own words for the last one that did not.
    pub fn open(names: &[&str]) -> Result<Self, String> {
        const RTLD_NOW: c_int = 2;
        const RTLD_GLOBAL: c_int = 0x100;
        let mut last = String::new();
        for name in names {
            let c = CString::new(*name).map_err(|e| e.to_string())?;
            // SAFETY: a valid C string; a null result is handled.
            let handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
            if !handle.is_null() {
                return Ok(Self(handle));
            }
            last = unsafe { text(dlerror()) };
        }
        Err(last)
    }

    /// A function the library exports, as `T` (an `extern "C" fn` type).
    ///
    /// # Safety
    ///
    /// `T` must be the function's true signature.
    ///
    /// # Errors
    ///
    /// When the library does not export it.
    pub unsafe fn get<T: Copy>(&self, name: &str) -> Result<T, String> {
        let c = CString::new(name).map_err(|e| e.to_string())?;
        let symbol = dlsym(self.0, c.as_ptr());
        if symbol.is_null() {
            return Err(format!("the library has no {name}"));
        }
        Ok(std::mem::transmute_copy(&symbol))
    }
}

/// A C string the library handed back, as Rust text.
///
/// # Safety
///
/// `text` is null or a valid NUL-terminated string.
#[must_use]
pub unsafe fn text(text: *const c_char) -> String {
    if text.is_null() {
        String::new()
    } else {
        CStr::from_ptr(text).to_string_lossy().into_owned()
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_c_library_opens_and_answers() {
        let libc = Library::open(&["libc.so.6"]).unwrap();
        let strlen: unsafe extern "C" fn(*const c_char) -> usize =
            unsafe { libc.get("strlen") }.unwrap();
        let word = CString::new("abraxas").unwrap();
        assert_eq!(unsafe { strlen(word.as_ptr()) }, 7);
        assert!(Library::open(&["libnot-here.so.9"]).is_err());
    }
}
