// Legacy Shell_NotifyIcon event format keeps WM_LBUTTONUP/WM_RBUTTONUP
// in LPARAM. The hidden top-level dock still receives shell callbacks.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const TRAY_EVENT: u32 = WM_APP + 6;
const TRAY_MENU: u32 = WM_APP + 7;
const RELAUNCH: u32 = WM_APP + 8;
unsafe fn wave_icon() -> HICON {
    let mut pixels = [0u32; 16 * 16];
    let mut mask = [255u8; 32];
    for y in 0..16 {
        for x in 0..16 {
            let d = (2 * x as i32 - 15).pow(2) + (2 * y as i32 - 15).pow(2);
            if d <= 225 {
                let crest = 7 + (2.0 * (x as f32 * 0.43).sin()).round() as i32;
                pixels[y * 16 + x] = if (y as i32 - crest).abs() <= 1 {
                    0xffffffff
                } else if (y as i32) < crest {
                    0xff2796db
                } else {
                    0xff134780
                };
                mask[y * 2 + x / 8] &= !(128u8 >> (x % 8));
            }
        }
    }
    CreateIcon(
        GetModuleHandleW(null()),
        16,
        16,
        1,
        32,
        mask.as_ptr(),
        pixels.as_ptr() as _,
    )
}
unsafe fn notify(h: HWND, op: u32) -> bool {
    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of_val(&data) as _;
    data.hWnd = h;
    data.uID = 1;
    let icon = if op == NIM_DELETE { 0 } else { wave_icon() };
    if op != NIM_DELETE {
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = TRAY_EVENT;
        data.hIcon = if icon == 0 {
            LoadIconW(0, IDI_APPLICATION)
        } else {
            icon
        };
        let tip = wide("Tidalino · Settings and wallpaper");
        let mut buffer = [0u16; 128];
        buffer[..tip.len()].copy_from_slice(&tip);
        data.szTip = buffer;
    }
    let ok = Shell_NotifyIconW(op, &data) != 0;
    if icon != 0 {
        DestroyIcon(icon);
    }
    ok
}
unsafe fn add_tray(h: HWND) -> bool {
    notify(h, NIM_ADD) || notify(h, NIM_MODIFY)
}
