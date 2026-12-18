// Pin the static first-party mpv executable; do not run an arbitrary neighbor.
use windows_sys::Win32::Security::Cryptography::*;

const MPV_HASH: &str = "369e85435e4ec614543ff084284cc533d936b570cf7961003aedd71e5ae0b738";

fn bundled_mpv() -> Option<PathBuf> {
    let file = std::env::current_exe().ok()?;
    let dir = file.parent()?.join("mpv");
    let exe = dir.join("mpv.exe");
    (valid_exe(&exe) && matches_sha256(&exe, MPV_HASH, 164841472)).then_some(exe)
}

fn matches_sha256(path: &Path, expected: &str, size: u64) -> bool {
    fn digest(mut file: fs::File) -> Option<[u8; 32]> {
        unsafe {
            let mut algorithm: BCRYPT_ALG_HANDLE = null_mut();
            if BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_SHA256_ALGORITHM, null(), 0) != 0
            {
                return None;
            }
            let mut hash: BCRYPT_HASH_HANDLE = null_mut();
            let result = (|| {
                // Windows 10 can allocate the per-hash object internally.
                if BCryptCreateHash(algorithm, &mut hash, null_mut(), 0, null(), 0, 0) != 0 {
                    return None;
                }
                let mut data = vec![0; 128 * 1024];
                loop {
                    let n = file.read(&mut data).ok()?;
                    if n == 0 {
                        break;
                    }
                    if BCryptHashData(hash, data.as_ptr(), n as u32, 0) != 0 {
                        return None;
                    }
                }
                let mut out = [0; 32];
                (BCryptFinishHash(hash, out.as_mut_ptr(), out.len() as u32, 0) == 0).then_some(out)
            })();
            if !hash.is_null() {
                BCryptDestroyHash(hash);
            }
            BCryptCloseAlgorithmProvider(algorithm, 0);
            result
        }
    }
    let Ok(f) = fs::File::open(path) else {
        return false;
    };
    if f.metadata()
        .ok()
        .is_none_or(|m| !m.is_file() || m.len() != size)
    {
        return false;
    }
    digest(f).is_some_and(|bytes| {
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() == expected
    })
}
