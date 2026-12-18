use std::{
    io::{BufReader, Cursor},
    path::Path,
    sync::Arc,
};
type Reader = gif::Decoder<BufReader<Cursor<Arc<[u8]>>>>;
pub struct Animation {
    data: Arc<[u8]>,
    reader: Reader,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    disposal: gif::DisposalMethod,
    rect: [usize; 4],
    previous: Vec<u32>,
    pub delay: u32,
}
const BAD: &str = "Invalid or incomplete GIF. Choose a different local file.";
fn reader(data: Arc<[u8]>) -> Result<Reader, &'static str> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options
        .read_info(BufReader::new(Cursor::new(data)))
        .map_err(|_| BAD)
}
impl Animation {
    pub fn open(p: &Path) -> Result<Self, &'static str> {
        if std::fs::metadata(p).map_err(|_| BAD)?.len() > 32 * 1024 * 1024 {
            return Err("For GIFs over 32 MiB use a smaller file or convert to video.");
        }
        let data: Arc<[u8]> = std::fs::read(p).map_err(|_| BAD)?.into();
        let r = reader(data.clone())?;
        let (width, height) = (r.width() as usize, r.height() as usize);
        if width * height == 0 || width * height > 4096 * 2160 {
            return Err("GIF dimensions outside the supported range.");
        }
        let mut a = Self {
            data,
            reader: r,
            width,
            height,
            pixels: vec![0; width * height],
            disposal: gif::DisposalMethod::Keep,
            rect: [0; 4],
            previous: Vec::new(),
            delay: 0,
        };
        a.advance()?;
        Ok(a)
    }
    pub fn advance(&mut self) -> Result<(), &'static str> {
        let [x, y, w, h] = self.rect;
        match self.disposal {
            gif::DisposalMethod::Background => {
                for row in y..y + h {
                    let i = row * self.width + x;
                    self.pixels[i..i + w].fill(0)
                }
            }
            gif::DisposalMethod::Previous => self.pixels.copy_from_slice(&self.previous),
            _ => {}
        }
        let f = match self.reader.read_next_frame().map_err(|_| BAD)? {
            Some(f) => f,
            None => {
                self.reader = reader(self.data.clone())?;
                self.pixels.fill(0);
                self.reader.read_next_frame().map_err(|_| BAD)?.ok_or(BAD)?
            }
        };
        let (x, y, w, h) = (
            f.left as usize,
            f.top as usize,
            f.width as usize,
            f.height as usize,
        );
        if x + w > self.width || y + h > self.height || w * h == 0 {
            return Err(BAD);
        }
        self.rect = [x, y, w, h];
        self.disposal = f.dispose;
        if self.disposal == gif::DisposalMethod::Previous {
            self.previous.clone_from(&self.pixels);
        }
        for (i, p) in f.buffer.chunks_exact(4).enumerate() {
            if p[3] != 0 {
                self.pixels[(y + i / w) * self.width + x + i % w] =
                    u32::from_be_bytes([0, p[0], p[1], p[2]])
            }
        }
        self.delay = (f.delay as u32 * 10).max(20);
        Ok(())
    }
}
