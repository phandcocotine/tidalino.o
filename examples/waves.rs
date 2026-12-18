// Generate a seamless 6-second loop using a fixed blue palette.
use std::f32::consts::TAU;
fn main() {
    const W: u16 = 48;
    const H: u16 = 27;
    let mut palette = Vec::new();
    for (a, b) in [
        ([7., 19., 52.], [33., 115., 200.]),
        ([33., 115., 200.], [139., 241., 255.]),
        ([20., 27., 75.], [145., 107., 236.]),
        ([145., 107., 236.], [245., 169., 218.]),
    ] {
        for i in 0..64 {
            for k in 0..3 {
                palette.push((a[k] + (b[k] - a[k]) * i as f32 / 63.) as u8)
            }
        }
    }
    let mut out =
        gif::Encoder::new(std::fs::File::create("sample.gif").unwrap(), W, H, &palette).unwrap();
    out.set_repeat(gif::Repeat::Infinite).unwrap();
    for frame in 0..75 {
        let t = TAU * frame as f32 / 75.;
        let mut data = vec![0; W as usize * H as usize];
        for col in 0..W {
            let x = col as f32 / W as f32;
            let sw = 0.08 * (3. * x + t).sin();
            let a = 0.51 + 0.22 * (4.8 * x + sw + 0.35 * t.sin()).cos() + sw;
            let b = 0.57 + 0.18 * (5.4 * x - 1.5 - 0.45 * t.cos()).cos() - sw;
            let c = 0.75 + 0.17 * (6.3 * x + 1.7 + 0.7 * t.cos()).sin() + sw * 0.3;
            for row in 0..H {
                let y = row as f32 / H as f32;
                let val = if y > c {
                    100. * (-6. * (y - c)).exp() + 8.
                } else if y > b {
                    128. + 110. * (-6. * (y - b)).exp()
                } else if y > a {
                    119. * (-5. * (y - a)).exp()
                } else {
                    12. + 43. * y + 18. * (4. * x + t).sin() + 70. * (-17. * (a - y)).exp()
                };
                data[row as usize * W as usize + col as usize] = val.clamp(0., 255.) as u8;
            }
        }
        let mut f = gif::Frame::from_indexed_pixels(W, H, data, None);
        f.delay = 8;
        out.write_frame(&f).unwrap();
    }
}
