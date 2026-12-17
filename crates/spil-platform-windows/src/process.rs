use spil_platform::PlatformError;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Owned, PWSTR};

use crate::mixer;

#[allow(unsafe_code)]
pub(crate) fn name(pid: u32) -> Result<String, PlatformError> {
    // SAFETY: OpenProcess returns a new non-inheritable handle. Owned closes it
    // exactly once, including on failure to read the image name.
    let process = unsafe {
        Owned::new(
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                .map_err(std::io::Error::from)?,
        )
    };
    let mut path = vec![0u16; 32_768];
    let mut len = path.len() as u32;
    // SAFETY: len is the writable capacity in UTF-16 units. On success the
    // returned count excludes the terminating NUL.
    unsafe {
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
    }
    .map_err(std::io::Error::from)?;
    let image = String::from_utf16_lossy(&path[..len as usize]);
    Ok(mixer::process_name(&image).to_owned())
}
