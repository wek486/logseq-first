use std::path::PathBuf;

#[cfg(windows)]
pub(super) fn clipboard_paths() -> Vec<PathBuf> {
    use std::{
        ffi::{OsString, c_void},
        os::windows::ffi::OsStringExt,
        ptr,
    };
    const CF_HDROP: u32 = 15;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn DragQueryFileW(drop: *mut c_void, index: u32, buffer: *mut u16, capacity: u32) -> u32;
    }
    struct OpenClipboardGuard;
    impl Drop for OpenClipboardGuard {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    // CF_HDROP is owned by the clipboard, so query each path before closing it.
    if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
        return Vec::new();
    }
    let _guard = OpenClipboardGuard;
    let drop = unsafe { GetClipboardData(CF_HDROP) };
    if drop.is_null() {
        return Vec::new();
    }
    let count = unsafe { DragQueryFileW(drop, u32::MAX, ptr::null_mut(), 0) };
    (0..count)
        .filter_map(|index| {
            let capacity =
                unsafe { DragQueryFileW(drop, index, ptr::null_mut(), 0) }.checked_add(1)?;
            let mut buffer = vec![0; capacity as usize];
            let length = unsafe { DragQueryFileW(drop, index, buffer.as_mut_ptr(), capacity) };
            (length > 0 && length < capacity)
                .then(|| PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
        })
        .collect()
}

#[cfg(not(windows))]
pub(super) fn clipboard_paths() -> Vec<PathBuf> {
    Vec::new()
}
