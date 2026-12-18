use windows_sys::Win32::System::Registry::*;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
// Keep the existing registry value so upgrades can repair an old sign-in path.
const RUN_NAME: &str = "Tideline";

unsafe fn startup_registration() -> Result<Option<String>, u32> {
    let mut value = [0u16; 261];
    let mut size = std::mem::size_of_val(&value) as u32;
    let status = RegGetValueW(
        HKEY_CURRENT_USER,
        wide(RUN_KEY).as_ptr(),
        wide(RUN_NAME).as_ptr(),
        RRF_RT_REG_SZ,
        null_mut(),
        value.as_mut_ptr().cast(),
        &mut size,
    );
    match status {
        ERROR_SUCCESS => Ok(Some(String::from_utf16_lossy(
            &value[..value.iter().position(|v| *v == 0).unwrap_or(value.len())],
        ))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Ok(Some(String::new())),
        code => Err(code),
    }
}

unsafe fn current_startup_state() -> Result<StartupState, u32> {
    let path = std::env::current_exe().map_err(|_| ERROR_INVALID_NAME)?;
    let path = path.to_str().ok_or(ERROR_INVALID_NAME)?;
    Ok(startup_state(path, startup_registration()?.as_deref()))
}

unsafe fn toggle_startup() -> Result<(), u32> {
    let state = current_startup_state()?;
    let name = wide(RUN_NAME);
    let key_name = wide(RUN_KEY);
    let mut key = 0;
    let cmd = if state == StartupState::Current {
        None
    } else {
        Some(wide(
            std::env::current_exe()
                .ok()
                .and_then(|p| p.to_str().and_then(startup_command))
                .ok_or(ERROR_FILENAME_EXCED_RANGE)?,
        ))
    };
    let status = match cmd {
        Some(_) => RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_name.as_ptr(),
            0,
            null(),
            0,
            KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        ),
        None => RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_name.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        ),
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let status = match cmd {
        Some(w) => RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            w.as_ptr().cast(),
            (w.len() * 2) as u32,
        ),
        None => RegDeleteValueW(key, name.as_ptr()),
    };
    RegCloseKey(key);
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(status)
    }
}
