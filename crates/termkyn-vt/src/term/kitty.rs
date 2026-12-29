//! Images with the Kitty protocol: they are sent once and then placed wherever needed.

use super::*;
use std::io::Read;

/// Maximum memory for the stored images.
const QUOTA: usize = 256 << 20;

#[derive(Default)]
pub struct Store {
    images: HashMap<u32, Rc<Image>>,
    /// In the order they arrived: the oldest go first.
    order: VecDeque<u32>,
    used: usize,
    /// Arriving in chunks: the first one's data and what has accumulated.
    pending: Option<(Args, Vec<u8>)>,
    next_id: u32,
}

impl Store {
    fn add(&mut self, id: u32, im: Image) -> Rc<Image> {
        self.remove(id);
        self.used += im.bytes();
        let im = Rc::new(im);
        self.images.insert(id, im.clone());
        self.order.push_back(id);
        while self.used > QUOTA && self.order.len() > 1 {
            if let Some(old) = self.order.front().copied() {
                self.remove(old);
            }
        }
        im
    }

    fn remove(&mut self, id: u32) {
        if let Some(im) = self.images.remove(&id) {
            self.used -= im.bytes();
            self.order.retain(|i| *i != id);
        }
    }
}

/// The keys of a command (`a=T,f=100,…`).
#[derive(Clone, Default)]
struct Args {
    v: Vec<(u8, i64)>,
}

impl Args {
    fn parse(d: &[u8]) -> Args {
        let mut v = Vec::new();
        for kv in d.split(|b| *b == b',') {
            if let [k, b'=', val @ ..] = kv {
                // Letters (a=T) are stored as their code.
                let n = std::str::from_utf8(val)
                    .ok()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| val.first().map(|&b| i64::from(b)));
                if let Some(n) = n {
                    v.push((*k, n));
                }
            }
        }
        Args { v }
    }

    fn get(&self, k: u8) -> Option<i64> {
        self.v.iter().find(|(n, _)| *n == k).map(|(_, v)| *v)
    }

    fn num(&self, k: u8) -> u32 {
        self.get(k).unwrap_or(0).clamp(0, i64::from(u32::MAX)) as u32
    }

    fn letter(&self, k: u8, def: u8) -> u8 {
        self.get(k).map_or(def, |v| v as u8)
    }
}

impl Core {
    pub(super) fn graphics(&mut self, d: &[u8]) {
        let cut = d.iter().position(|b| *b == b';').unwrap_or(d.len());
        let args = Args::parse(&d[..cut]);
        let data = image::base64(d.get(cut + 1..).unwrap_or(&[]));
        let more = args.num(b'm') == 1;
        // The chunks that follow only bring data.
        if let Some((first, mut buf)) = self.images.pending.take() {
            if buf.len() + data.len() <= QUOTA {
                buf.extend_from_slice(&data);
                if more {
                    self.images.pending = Some((first, buf));
                } else {
                    self.graphics_do(first, buf);
                }
            }
            return;
        }
        if more {
            self.images.pending = Some((args, data));
        } else {
            self.graphics_do(args, data);
        }
    }

    fn graphics_do(&mut self, a: Args, data: Vec<u8>) {
        let action = a.letter(b'a', b't');
        let res = match action {
            b't' | b'T' | b'q' => self.receive(&a, data, action),
            b'p' => self.show(&a, a.num(b'i')).map(|_| a.num(b'i')),
            b'd' => {
                self.delete(&a);
                return;
            }
            _ => Err("ENOTSUP:no"),
        };
        // `q` turns off the replies: 1 the good ones, 2 all of them.
        let quiet = a.num(b'q');
        let (id, num, pid) = (a.num(b'i'), a.num(b'I'), a.num(b'p'));
        if id == 0 && num == 0 || quiet >= 2 || quiet == 1 && res.is_ok() {
            return;
        }
        let shown = res.unwrap_or(id);
        let mut s = format!("\x1b_Gi={shown}");
        if num != 0 {
            s += &format!(",I={num}");
        }
        if pid != 0 {
            s += &format!(",p={pid}");
        }
        s += &format!(";{}\x1b\\", res.err().unwrap_or("OK"));
        self.say(&s);
    }

    fn receive(&mut self, a: &Args, data: Vec<u8>, action: u8) -> Result<u32, &'static str> {
        let data = match a.letter(b't', b'd') {
            b'd' => data,
            b'f' | b't' => {
                let path = std::path::PathBuf::from(String::from_utf8_lossy(&data).into_owned());
                let path = path.canonicalize().map_err(|_| "ENOENT:no file")?;
                let meta = std::fs::metadata(&path).map_err(|_| "ENOENT:no file")?;
                // The system's own say they are empty and some never end.
                let system = ["/proc", "/sys", "/dev"].iter().any(|d| path.starts_with(d));
                if !meta.is_file() || meta.len() > QUOTA as u64 || system && !path.starts_with("/dev/shm") {
                    return Err("EINVAL:bad file");
                }
                let mut d = Vec::new();
                let file = std::fs::File::open(&path).map_err(|_| "EPERM:unreadable")?;
                file.take(QUOTA as u64).read_to_end(&mut d).map_err(|_| "EPERM:unreadable")?;
                // Only what claims to be temporary and from this protocol is deleted.
                let temp =
                    path.starts_with("/tmp") || path.starts_with("/dev/shm") || path.starts_with(std::env::temp_dir());
                if a.letter(b't', b'd') == b't' && temp && path.to_string_lossy().contains("tty-graphics-protocol") {
                    let _ = std::fs::remove_file(&path);
                }
                d
            }
            _ => return Err("ENOTSUP:medium"),
        };
        let (w, h) = (a.num(b's'), a.num(b'v'));
        let data = if a.letter(b'o', 0) == b'z' {
            let max = if w > 0 { (w as usize).saturating_mul(h as usize).saturating_mul(4) } else { QUOTA };
            self.decoders.and_then(|d| (d.inflate)(&data, max.min(QUOTA))).ok_or("EINVAL:zlib")?
        } else {
            data
        };
        let im = match a.get(b'f').unwrap_or(32) {
            100 => self.decoders.and_then(|d| (d.image)(&data)).ok_or("EBADPNG:bad image")?,
            f @ (24 | 32) => {
                let bpp = f as usize / 8;
                let n = (w as usize).checked_mul(h as usize).ok_or("EINVAL:size")?;
                if n == 0 || w > image::MAX_SIDE || h > image::MAX_SIDE || data.len() < n * bpp {
                    return Err("ENODATA:short");
                }
                let rgba = if bpp == 4 {
                    data[..n * 4].to_vec()
                } else {
                    data[..n * 3].chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect()
                };
                Image::new(w, h, rgba)
            }
            _ => return Err("EINVAL:format"),
        };
        if action == b'q' {
            return Ok(a.num(b'i'));
        }
        let id = match a.num(b'i') {
            0 => {
                self.images.next_id = self.images.next_id.wrapping_add(1) | 0x4000_0000;
                self.images.next_id
            }
            id => id,
        };
        self.images.add(id, im);
        if action == b'T' {
            self.show(a, id)?;
        }
        Ok(id)
    }

    fn show(&mut self, a: &Args, id: u32) -> Result<(), &'static str> {
        // The placeholders (U=1) are not supported: the program uses another way.
        if a.num(b'U') == 1 {
            return Err("ENOTSUP:placeholders");
        }
        let im = self.images.images.get(&id).cloned().ok_or("ENOENT:no image")?;
        let (sx, sy) = (a.num(b'x').min(im.w - 1), a.num(b'y').min(im.h - 1));
        let cut = |v: u32, max: u32| if v == 0 { max } else { v.min(max) };
        let (sw, sh) = (cut(a.num(b'w'), im.w - sx), cut(a.num(b'h'), im.h - sy));
        let (dx, dy) = (a.num(b'X').min(u32::from(self.cell_px.0)), a.num(b'Y').min(u32::from(self.cell_px.1)));
        let (cw, ch) = (f32::from(self.cell_px.0.max(1)), f32::from(self.cell_px.1.max(1)));
        let ratio = sh as f32 / sw.max(1) as f32 * cw / ch;
        let cells = |v: f32| v.ceil().clamp(1.0, 4096.0) as u16;
        let (c, r) = (a.num(b'c').min(4096), a.num(b'r').min(4096));
        let (cols, rows, px) = match (c, r) {
            (0, 0) => {
                let (c, r) = self.cells_for(sw + dx, sh + dy);
                (c, r, (sw, sh))
            }
            (c, 0) => (c as u16, cells(c as f32 * ratio), (0, 0)),
            (0, r) => (cells(r as f32 / ratio), r as u16, (0, 0)),
            (c, r) => (c as u16, r as u16, (0, 0)),
        };
        let pid = a.num(b'p');
        if pid != 0 {
            self.remove_images(|_, p| (p.id, p.pid) == (id, pid));
        }
        let p = Placement {
            image: im,
            id,
            pid,
            key: 0,
            col: 0,
            cols,
            rows,
            dx: dx as u16,
            dy: dy as u16,
            px,
            src: (sx, sy, sw, sh),
            z: a.get(b'z').unwrap_or(0).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        };
        self.place(p, (a.num(b'C') != 1).then_some(true));
        Ok(())
    }

    /// Removes the images that satisfy `f` (screen row where they start, and the image).
    fn remove_images(&mut self, f: impl Fn(usize, &Placement) -> bool) {
        for y in 0..self.rows() {
            if self.grid.row(y).images.as_ref().is_some_and(|l| l.iter().any(|p| f(y, p))) {
                let row = self.grid.row_mut(y);
                if let Some(l) = &mut row.images {
                    l.retain(|p| !f(y, p));
                    if l.is_empty() {
                        row.images = None;
                    }
                }
            }
        }
    }

    fn delete(&mut self, a: &Args) {
        let how = a.letter(b'd', b'a');
        let (id, pid) = (a.num(b'i'), a.num(b'p'));
        let (cx, cy) = (self.x, self.y);
        let (x, y) = (a.num(b'x') as usize, a.num(b'y') as usize);
        let z = a.get(b'z').unwrap_or(0) as i32;
        let covers = |r: usize, p: &Placement, x: usize, y: usize| {
            let c = usize::from(p.col);
            (c..c + usize::from(p.cols)).contains(&x) && (r..r + usize::from(p.rows)).contains(&y)
        };
        match how.to_ascii_lowercase() {
            b'a' => self.remove_images(|_, _| true),
            b'i' => self.remove_images(|_, p| p.id == id && (pid == 0 || p.pid == pid)),
            b'c' => self.remove_images(|r, p| covers(r, p, cx, cy)),
            b'p' => self.remove_images(|r, p| covers(r, p, x.wrapping_sub(1), y.wrapping_sub(1))),
            b'x' => self.remove_images(|r, p| covers(r, p, x.wrapping_sub(1), r)),
            b'y' => self.remove_images(|r, p| covers(r, p, usize::from(p.col), y.wrapping_sub(1))),
            b'z' => self.remove_images(|_, p| p.z == z),
            _ => return,
        }
        // In uppercase, it also releases the data.
        match how {
            b'I' => self.images.remove(id),
            b'A' => self.images = Store { next_id: self.images.next_id, ..Store::default() },
            _ => {}
        }
    }
}
