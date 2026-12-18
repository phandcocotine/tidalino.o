fn clock(t: i64) -> String {
    let secs = t / 10000000;
    format!("{}:{:02}", secs / 60, secs % 60)
}
unsafe fn pill(dc: HDC, x: i32, y: i32, w: i32, h: i32, c: u32) {
    if w <= 0 || h <= 0 {
        return;
    }
    let b = CreateSolidBrush(c);
    let r = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, h, h);
    FillRgn(dc, r, b);
    DeleteObject(r);
    DeleteObject(b);
}
unsafe fn label_impl(
    dc: HDC,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    sz: i32,
    bold: bool,
    color: u32,
    center: bool,
    marquee: Option<(u64, i32)>,
) -> bool {
    let font = CreateFontW(
        -sz,
        0,
        0,
        0,
        if bold { 600 } else { 400 },
        0,
        0,
        0,
        1,
        0,
        0,
        4,
        0,
        wide("Segoe UI").as_ptr(),
    );
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, color);
    let mut r = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let words = wide(text);
    let mut extent: SIZE = zeroed();
    let len = (words.len() - 1) as i32;
    let overflow = marquee.is_some()
        && len != 0
        && GetTextExtentPoint32W(dc, words.as_ptr(), len, &mut extent) != 0
        && extent.cx > w;
    if let Some((elapsed, speed)) = marquee.filter(|_| overflow) {
        let saved = SaveDC(dc);
        if saved != 0 {
            IntersectClipRect(dc, x, y, x + w, y + h);
            let offset = marquee_offset(extent.cx, w, elapsed, speed);
            r.left -= offset;
            r.right = r.left + extent.cx + 4;
            DrawTextW(
                dc,
                words.as_ptr(),
                len,
                &mut r,
                DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            RestoreDC(dc, saved);
        }
    } else {
        DrawTextW(
            dc,
            words.as_ptr(),
            len,
            &mut r,
            DT_VCENTER
                | DT_SINGLELINE
                | DT_END_ELLIPSIS
                | DT_NOPREFIX
                | if center { DT_CENTER } else { 0 },
        );
    }
    SelectObject(dc, old);
    DeleteObject(font);
    overflow
}
unsafe fn label(
    dc: HDC,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    sz: i32,
    bold: bool,
    color: u32,
    center: bool,
) {
    label_impl(dc, text, x, y, w, h, sz, bold, color, center, None);
}

fn color([r, g, b]: [u8; 3]) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}
fn mix(a: [u8; 3], b: [u8; 3], n: u32) -> u32 {
    color(std::array::from_fn(|i| {
        ((a[i] as u32 * (100 - n) + b[i] as u32 * n) / 100) as u8
    }))
}
unsafe fn round(dc: HDC, r: [i32; 4], radius: i32, fill: u32) {
    let [x, y, w, h] = r;
    if w <= 0 || h <= 0 {
        return;
    }
    let b = CreateSolidBrush(fill);
    let region = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, radius, radius);
    FillRgn(dc, region, b);
    DeleteObject(region);
    DeleteObject(b);
}
/// Layered rim highlights, shadows and tint; no captured desktop or compositor hook.
unsafe fn glass(dc: HDC, r: [i32; 4], radius: i32, tint: [u8; 3], glow: u32, bevel: i32) {
    let [x, y, w, h] = r;
    for i in 0..=bevel {
        let n = glow * ((bevel - i) as u32).pow(2) / (bevel.max(1) as u32).pow(2);
        round(
            dc,
            [x + i, y + i, w - 2 * i, h - 2 * i],
            (radius - i * 2).max(2),
            mix(tint, [255; 3], n),
        );
    }
    let region = CreateRoundRectRgn(
        x + bevel,
        y + bevel,
        x + w - bevel + 1,
        y + h - bevel + 1,
        (radius - 2 * bevel).max(2),
        (radius - 2 * bevel).max(2),
    );
    let state = SaveDC(dc);
    ExtSelectClipRgn(dc, region, RGN_AND);
    let c = mix(tint, [246, 231, 234], 12);
    let expand = |part: u32| (part as u16 & 255) << 8;
    let vertices = [
        TRIVERTEX {
            x: x + bevel,
            y: y + bevel,
            Red: expand(c),
            Green: expand(c >> 8),
            Blue: expand(c >> 16),
            Alpha: 0,
        },
        TRIVERTEX {
            x: x + w - bevel + 1,
            y: y + h - bevel + 1,
            Red: (tint[0] as u16) << 8,
            Green: (tint[1] as u16) << 8,
            Blue: (tint[2] as u16) << 8,
            Alpha: 0,
        },
    ];
    let mesh = GRADIENT_RECT {
        UpperLeft: 0,
        LowerRight: 1,
    };
    GdiGradientFill(
        dc,
        vertices.as_ptr(),
        2,
        (&mesh as *const GRADIENT_RECT).cast(),
        1,
        GRADIENT_FILL_RECT_V,
    );
    RestoreDC(dc, state);
    DeleteObject(region);
}
unsafe fn triangle(dc: HDC, x: i32, y: i32, half: i32, next: bool, fill: u32) {
    let sign = if next { 1 } else { -1 };
    let brush = CreateSolidBrush(fill);
    let ob = SelectObject(dc, brush);
    let op = SelectObject(dc, GetStockObject(NULL_PEN));
    let pts = [
        POINT {
            x: x - sign * half,
            y: y - half,
        },
        POINT {
            x: x + sign * half,
            y,
        },
        POINT {
            x: x - sign * half,
            y: y + half,
        },
    ];
    Polygon(dc, pts.as_ptr(), 3);
    SelectObject(dc, op);
    SelectObject(dc, ob);
    DeleteObject(brush);
}
impl View {
    fn geometry(&self) -> DockDesign {
        DockDesign::new(self.step, self.icons.len())
    }
    fn text_elapsed(&self, expanded: bool) -> u64 {
        let start = if expanded {
            self.expanded_since
        } else {
            self.track_since
        };
        start.map_or(0, |t| t.elapsed().as_millis() as u64)
    }
    fn control_y(&self, kind: i32) -> i32 {
        self.geometry().px(if kind == 1 { 80 } else { 124 })
    }
    fn input(&self, x: i32, y: i32, captured: bool) -> Option<Input> {
        let g = self.geometry();
        let p = |n| g.px(n);
        let m = &self.panel;
        if !self.expanded || self.step <= 0 || (!captured && !g.panel_contains(x, y)) {
            return None;
        }
        let f = |a: i32, b: i32| ((x - a) as f32 / (b - a).max(1) as f32).clamp(0., 1.);
        if (p(71)..p(94)).contains(&y) && m.seek {
            return Some(Input::Seek(f(p(18), g.panel_w - p(18))));
        }
        if (p(104)..p(145)).contains(&y) {
            if (captured || x >= p(187)) && m.volume.is_some() {
                return Some(Input::Volume(f(p(193), g.panel_w - p(21))));
            }
            for (i, cx) in [29, 49, 69].into_iter().enumerate() {
                if (x - p(cx)).abs() <= p(8) && m.extra[i] {
                    return Some(Input::Extra(i));
                }
            }
            for (i, cx) in [p(93), p(123), p(153)].into_iter().enumerate() {
                if (x - cx).abs() <= p(14) && m.buttons[i] {
                    return Some(Input::Key(i));
                }
            }
        }
        None
    }
    unsafe fn draw_media(&self, dc: HDC) -> bool {
        let g = self.geometry();
        let p = |n| g.px(n);
        let m = &self.panel;
        let tint = self.theme.tint();
        glass(
            dc,
            [0, 0, g.panel_w, g.panel_h],
            p(56),
            tint,
            54,
            p(8).max(1),
        );
        let overflow = label_impl(
            dc,
            if m.title.is_empty() {
                "Now Playing"
            } else {
                &m.title
            },
            p(18),
            p(18),
            g.panel_w - 2 * p(18),
            p(31),
            p(22).max(7),
            true,
            0xfaf8fe,
            true,
            Some((self.text_elapsed(true), p(40))),
        );
        label(
            dc,
            &m.artist,
            p(18),
            p(50),
            g.panel_w - 2 * p(18),
            p(16),
            p(12).max(6),
            false,
            0xe6dee1,
            true,
        );
        // A compact seek strip, retained separately from app volume.
        let x = p(18);
        let end = g.panel_w - p(18);
        let y = p(80);
        let thick = p(2).max(1);
        pill(dc, x, y, end - x, thick, 0x897c80);
        if m.duration > 0 {
            let at = (m.elapsed as f64 / m.duration as f64).clamp(0., 1.);
            let pos = x + ((end - x) as f64 * at) as i32;
            pill(dc, x, y, pos - x, thick, 0xdab08a);
            if m.seek {
                pill(dc, pos - p(3), y - p(2), p(6), p(6), 0xf7f4ff);
            }
        }
        let time = format!("{} / {}", clock(m.elapsed), clock(m.duration));
        label(
            dc,
            &time,
            p(18),
            p(87),
            p(110),
            p(10),
            p(8).max(5),
            false,
            0xe1d8df,
            false,
        );
        glass(
            dc,
            [p(14), p(111), g.panel_w - p(28), p(26)],
            p(20),
            [50, 55, 58],
            24,
            p(3).max(1),
        );
        for (i, (cx, glyph)) in [(29, "⤨"), (49, "↻"), (69, "■")].into_iter().enumerate() {
            let selected = if i == 0 {
                m.shuffle
            } else {
                i == 1 && m.repeat
            };
            let ink = if !m.extra[i] {
                0x8a8388
            } else if selected {
                0xffd5a1
            } else {
                0xffffff
            };
            label(
                dc,
                glyph,
                p(cx - 8),
                p(114),
                p(16),
                p(20),
                p(10).max(6),
                true,
                ink,
                true,
            );
        }
        for (i, c) in [93, 123, 153].into_iter().enumerate() {
            let x = p(c);
            let cy = p(124);
            let d = p(5).max(2);
            let on = m.buttons[i];
            let ink = if on { 0xffffff } else { 0x9d9194 };
            if i == 1 {
                glass(
                    dc,
                    [x - p(15), cy - p(15), p(30), p(30)],
                    p(30),
                    if on { [38, 91, 141] } else { [49, 62, 70] },
                    58,
                    p(5).max(1),
                );
                if m.playing {
                    for xx in [x - p(4), x + p(1)] {
                        pill(dc, xx, cy - d, p(3).max(1), 2 * d, ink);
                    }
                } else {
                    triangle(dc, x, cy, d, true, ink);
                }
            } else {
                triangle(dc, x, cy, d, i == 2, ink);
                pill(
                    dc,
                    x + if i == 0 { -d - p(2) } else { d },
                    cy - d,
                    p(2).max(1),
                    2 * d,
                    ink,
                );
            }
        }
        label(
            dc,
            "♪",
            p(169),
            p(114),
            p(14),
            p(20),
            p(12).max(6),
            true,
            0xf2e9ec,
            true,
        );
        let start = p(193);
        let end = g.panel_w - p(21);
        pill(dc, start, p(124), end - start, p(2).max(1), 0x9a8d91);
        if let Some(vol) = m.volume {
            let vx = start + ((end - start) as f32 * vol.clamp(0., 1.)) as i32;
            pill(dc, start, p(124), vx - start, p(2).max(1), 0xd3a985);
            glass(
                dc,
                [vx - p(4), p(121), p(8), p(8)],
                p(8),
                [44, 102, 156],
                68,
                p(2).max(1),
            );
        }
        overflow
    }
    unsafe fn paint(&self, h: HWND) {
        let mut ps = zeroed();
        let screen = BeginPaint(h, &mut ps);
        if self.render(screen) {
            stats(|s| s.dock_paints += 1);
        } else {
            let code = GetLastError();
            stats(|s| {
                s.dock_fail += 1;
                s.dock_error = code;
            });
        }
        EndPaint(h, &ps);
    }
    unsafe fn render(&self, screen: HDC) -> bool {
        if self.step <= 0 {
            return false;
        }
        let g = self.geometry();
        let p = |n| g.px(n);
        let w = g.width;
        let height = g.height(self.expanded);
        let y = if self.expanded { g.stack } else { 0 };
        let dc = CreateCompatibleDC(screen);
        if dc == 0 {
            return false;
        }
        let bitmap = CreateCompatibleBitmap(screen, w, height);
        if bitmap == 0 {
            DeleteDC(dc);
            return false;
        }
        let old = SelectObject(dc, bitmap);
        let tint = self.theme.tint();
        let bg = CreateSolidBrush(color(tint));
        let rect = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: height,
        };
        FillRect(dc, &rect, bg);
        DeleteObject(bg);
        let panel_scroll = self.expanded && self.draw_media(dc);
        glass(dc, [0, y, w, g.dock_h], p(60), tint, 59, p(8).max(1));
        let media_tint = std::array::from_fn(|i| ((tint[i] as u16 * 80 + 241 * 20) / 100) as u8);
        let state = SaveDC(dc);
        let notch = CreateEllipticRgn(g.media_w - p(13), y + p(24), g.media_w + p(41), y + p(65));
        ExtSelectClipRgn(dc, notch, RGN_DIFF);
        glass(
            dc,
            [1, y + 1, g.media_w - 2, g.dock_h - 2],
            p(56),
            media_tint,
            57,
            p(9).max(1),
        );
        RestoreDC(dc, state);
        DeleteObject(notch);
        let tile_scroll = if self.editing {
            label(
                dc,
                "✓  Done editing",
                p(8),
                y + p(25),
                g.media_w - p(22),
                p(22),
                p(16).max(7),
                true,
                0xfff9fe,
                true,
            );
            label(
                dc,
                if self.icons.len() > 1 {
                    "Drag shortcuts to reorder"
                } else {
                    "Add shortcuts from the menu"
                },
                p(8),
                y + p(48),
                g.media_w - p(22),
                p(16),
                p(11).max(6),
                false,
                0xe8dfe5,
                true,
            );
            false
        } else {
            let spotify = self.panel.id.to_ascii_lowercase().contains("spotify");
            let badge = if spotify { 0x69d71e } else { 0xcdb1d9 };
            pill(dc, p(13), y + p(27), p(35), p(35), badge);
            label(
                dc,
                "♪",
                p(13),
                y + p(27),
                p(35),
                p(35),
                p(24).max(7),
                true,
                0x23171d,
                true,
            );
            let scroll = label_impl(
                dc,
                if self.panel.title.is_empty() {
                    "Now Playing"
                } else {
                    &self.panel.title
                },
                p(56),
                y + p(29),
                g.media_w - p(78),
                p(20),
                p(14).max(7),
                true,
                0xfff9fe,
                true,
                Some((self.text_elapsed(false), p(40))),
            );
            label(
                dc,
                &self.panel.artist,
                p(56),
                y + p(48),
                g.media_w - p(78),
                p(13),
                p(10).max(5),
                false,
                0xe8dfe5,
                true,
            );
            scroll
        };
        self.marquee_visible.set(panel_scroll || tile_scroll);
        for i in 0..self.icons.len() {
            let (index, selected) = match self.edit_press {
                Some(EditPress::Shortcut { from, to: Some(to) }) => {
                    (presentation::shortcut_at(i, from, to), i == to)
                }
                Some(EditPress::Shortcut { from, to: None }) => (i, i == from),
                _ => (i, false),
            };
            let ico = self.icons[index];
            let cx = g.media_w + i as i32 * g.step + g.step * 5 / 12;
            let cy = y + g.dock_h / 2;
            let lift = if self.editing {
                if selected {
                    1.0
                } else {
                    0.0
                }
            } else {
                self.lifts[i]
            };
            let q = (g.step as f32 * (0.70 + 0.042 * lift)).round() as i32;
            let h = p(62);
            if selected {
                round(
                    dc,
                    [cx - q / 2 - p(2), cy - h / 2 - p(2), q + p(4), h + p(4)],
                    h,
                    0xfff9fe,
                );
            }
            glass(
                dc,
                [cx - q / 2, cy - h / 2, q, h],
                h,
                tint,
                57 + (8.0 * lift) as u32,
                p(11).max(1),
            );
            let size = (g.step as f32 * (0.34 + 0.035 * lift)).round() as i32;
            let i = if ico == 0 {
                LoadIconW(0, IDI_APPLICATION)
            } else {
                ico
            };
            DrawIconEx(
                dc,
                cx - size / 2,
                cy - size / 2,
                i,
                size,
                size,
                0,
                0,
                DI_NORMAL,
            );
        }
        let ok = BitBlt(screen, 0, 0, w, height, dc, 0, 0, SRCCOPY) != 0;
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ok
    }
}
