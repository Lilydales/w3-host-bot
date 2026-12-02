//! Map preview for the Lobby panel: the picture stored inside the selected map.
//!
//! Warcraft III maps carry their own images: `war3mapPreview.tga` (the custom preview
//! shown in the game's lobby) and the minimap `war3mapMap.blp` / `.dds` / `.tga`. The
//! first one that can be read is shown. Reading happens once per selected map, on its
//! own thread; nothing is written and the map is not changed.
use iced::widget::image;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    thread,
};

/// Files tried in order: the lobby preview first, then the minimap.
const CANDIDATES: [&str; 4] = ["war3mapPreview.tga", "war3mapMap.dds", "war3mapMap.blp", "war3mapMap.tga"];
/// Largest image accepted (a map preview is at most a few hundred pixels per side).
const MAX_SIDE: u32 = 4096;
/// Largest map read for a preview.
const MAX_MAP_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Default)]
pub struct MapPreview {
    /// The map the current image (or note) belongs to.
    path: Option<PathBuf>,
    pub image: Option<image::Handle>,
    /// Why there is no image ("This map has no preview image." …).
    pub note: Option<String>,
    job: Option<Receiver<(PathBuf, Result<Rgba, String>)>>,
}

impl MapPreview {
    /// Starts reading the preview when the selected map changes.
    pub fn want(&mut self, map: Option<&Path>) {
        if self.path.as_deref() == map {
            return;
        }
        self.path = map.map(Path::to_path_buf);
        self.image = None;
        self.note = None;
        self.job = None;
        let Some(map) = map.map(Path::to_path_buf) else { return };
        let (sender, receiver) = mpsc::channel();
        if thread::Builder::new()
            .name("ghost-map-preview".into())
            .spawn(move || {
                let result = load(&map);
                let _ = sender.send((map, result));
            })
            .is_ok()
        {
            self.job = Some(receiver);
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        let (map, result) = match job.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                self.note = Some("The map preview could not be read.".into());
                return;
            }
        };
        self.job = None;
        if self.path.as_deref() != Some(map.as_path()) {
            return;
        }
        match result {
            Ok(picture) => {
                self.image = Some(image::Handle::from_rgba(picture.width, picture.height, picture.pixels));
            }
            Err(note) => self.note = Some(note),
        }
    }
}

fn load(map: &Path) -> Result<Rgba, String> {
    let size = std::fs::metadata(map).map_err(|_| "The map file could not be opened.".to_owned())?.len();
    if size > MAX_MAP_BYTES {
        return Err("The map is too large to read a preview from.".into());
    }
    let data = std::fs::read(map).map_err(|_| "The map file could not be read.".to_owned())?;
    let mut found = false;
    for name in CANDIDATES {
        let Ok(bytes) = ghost_reforged::w3c_patch::read_member(&data, name) else { continue };
        found = true;
        if let Ok(picture) = decode(name, &bytes) {
            return Ok(picture);
        }
    }
    Err(if found {
        "This map's preview image is in a format that cannot be shown.".into()
    } else {
        "This map has no preview image.".into()
    })
}

fn decode(name: &str, bytes: &[u8]) -> Result<Rgba, String> {
    let picture = match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some("tga") => tga(bytes),
        Some("dds") => dds(bytes),
        Some("blp") => blp(bytes),
        _ => None,
    }
    .ok_or_else(|| format!("{name} could not be decoded."))?;
    if picture.width == 0 || picture.height == 0 || picture.width > MAX_SIDE || picture.height > MAX_SIDE {
        return Err(format!("{name} has an unexpected size."));
    }
    Ok(picture)
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// TGA: uncompressed (type 2) or RLE (type 10) true-colour, 24 or 32 bits.
fn tga(b: &[u8]) -> Option<Rgba> {
    let id_len = *b.first()? as usize;
    let kind = *b.get(2)?;
    let (width, height) = (u32::from(u16_at(b, 12)?), u32::from(u16_at(b, 14)?));
    let depth = *b.get(16)?;
    let descriptor = *b.get(17)?;
    if !matches!(kind, 2 | 10) || !matches!(depth, 24 | 32) || *b.get(1)? != 0 {
        return None;
    }
    let bpp = usize::from(depth / 8);
    let count = (width as usize).checked_mul(height as usize)?;
    let mut src = b.get(18 + id_len..)?;
    let mut raw = Vec::with_capacity(count * bpp);
    if kind == 2 {
        raw.extend_from_slice(src.get(..count * bpp)?);
    } else {
        while raw.len() < count * bpp {
            let (&header, rest) = src.split_first()?;
            let run = usize::from(header & 0x7F) + 1;
            if header & 0x80 != 0 {
                let pixel = rest.get(..bpp)?;
                for _ in 0..run {
                    raw.extend_from_slice(pixel);
                }
                src = &rest[bpp..];
            } else {
                raw.extend_from_slice(rest.get(..run * bpp)?);
                src = &rest[run * bpp..];
            }
        }
        raw.truncate(count * bpp);
    }
    let top_down = descriptor & 0x20 != 0;
    let mut pixels = vec![0u8; count * 4];
    for y in 0..height as usize {
        let source_row = if top_down { y } else { height as usize - 1 - y };
        for x in 0..width as usize {
            let s = (source_row * width as usize + x) * bpp;
            let d = (y * width as usize + x) * 4;
            pixels[d] = raw[s + 2];
            pixels[d + 1] = raw[s + 1];
            pixels[d + 2] = raw[s];
            pixels[d + 3] = if bpp == 4 { raw[s + 3] } else { 255 };
        }
    }
    Some(Rgba { width, height, pixels }).map(opaque)
}

/// Minimaps and previews are shown without transparency (a transparent border would
/// show the panel through it).
fn opaque(mut picture: Rgba) -> Rgba {
    if picture.pixels.chunks(4).all(|p| p[3] == 0) {
        for p in picture.pixels.chunks_mut(4) {
            p[3] = 255;
        }
    }
    picture
}

fn rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u32;
    let g = ((c >> 5) & 63) as u32;
    let b = (c & 31) as u32;
    [(r * 255 / 31) as u8, (g * 255 / 63) as u8, (b * 255 / 31) as u8]
}

/// One DXT colour block → 16 RGBA pixels. `four` = always the 4-colour mode (DXT3/5).
fn color_block(block: &[u8], four: bool) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let (a, b) = (rgb565(c0), rgb565(c1));
    let mix = |wa: u32, wb: u32, div: u32| -> [u8; 4] {
        let ch = |i: usize| ((u32::from(a[i]) * wa + u32::from(b[i]) * wb) / div) as u8;
        [ch(0), ch(1), ch(2), 255]
    };
    let palette = if four || c0 > c1 {
        [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mix(2, 1, 3), mix(1, 2, 3)]
    } else {
        [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mix(1, 1, 2), [0, 0, 0, 0]]
    };
    let bits = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    std::array::from_fn(|i| palette[((bits >> (2 * i)) & 3) as usize])
}

/// DDS: DXT1, DXT3, DXT5 or uncompressed 32-bit, first mip level only.
fn dds(b: &[u8]) -> Option<Rgba> {
    if b.get(..4)? != b"DDS " {
        return None;
    }
    let height = u32_at(b, 12)?;
    let width = u32_at(b, 16)?;
    let pf_flags = u32_at(b, 80)?;
    let fourcc = b.get(84..88)?;
    let data = b.get(128..)?;
    let (w, h) = (width as usize, height as usize);
    let mut pixels = vec![0u8; w.checked_mul(h)?.checked_mul(4)?];
    if pf_flags & 0x4 == 0 {
        // Uncompressed: 32-bit with masks (BGRA is the usual layout).
        if u32_at(b, 88)? != 32 {
            return None;
        }
        let (rm, gm, bm, am) = (u32_at(b, 92)?, u32_at(b, 96)?, u32_at(b, 100)?, u32_at(b, 104)?);
        let channel = |v: u32, m: u32| if m == 0 { 255 } else { ((v & m) >> m.trailing_zeros()) as u8 };
        for (i, px) in data.get(..w * h * 4)?.chunks(4).enumerate() {
            let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
            pixels[i * 4..i * 4 + 4].copy_from_slice(&[channel(v, rm), channel(v, gm), channel(v, bm), channel(v, am)]);
        }
        return Some(opaque(Rgba { width, height, pixels }));
    }
    let (block_size, kind) = match fourcc {
        b"DXT1" => (8, 1),
        b"DXT3" => (16, 3),
        b"DXT5" => (16, 5),
        _ => return None,
    };
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let blocks = data.get(..bw * bh * block_size)?;
    for (index, block) in blocks.chunks(block_size).enumerate() {
        let (bx, by) = (index % bw, index / bw);
        let colour = &block[block_size - 8..];
        let mut out = color_block(colour, kind != 1);
        match kind {
            3 => {
                for (i, px) in out.iter_mut().enumerate() {
                    let nibble = (block[i / 2] >> (4 * (i % 2))) & 0xF;
                    px[3] = nibble * 17;
                }
            }
            5 => {
                let (a0, a1) = (u32::from(block[0]), u32::from(block[1]));
                let alphas: [u8; 8] = std::array::from_fn(|i| match i {
                    0 => a0 as u8,
                    1 => a1 as u8,
                    _ if a0 > a1 => ((a0 * (8 - i as u32) + a1 * (i as u32 - 1)) / 7) as u8,
                    6 => 0,
                    7 => 255,
                    _ => ((a0 * (6 - i as u32) + a1 * (i as u32 - 1)) / 5) as u8,
                });
                let bits = block[2..8].iter().rev().fold(0u64, |acc, &x| (acc << 8) | u64::from(x));
                for (i, px) in out.iter_mut().enumerate() {
                    px[3] = alphas[((bits >> (3 * i)) & 7) as usize];
                }
            }
            _ => {}
        }
        for (i, px) in out.iter().enumerate() {
            let (x, y) = (bx * 4 + i % 4, by * 4 + i / 4);
            if x < w && y < h {
                pixels[(y * w + x) * 4..][..4].copy_from_slice(px);
            }
        }
    }
    Some(opaque(Rgba { width, height, pixels }))
}

/// BLP1: palettised, or JPEG (Warcraft III's usual minimap format). First mip only.
fn blp(b: &[u8]) -> Option<Rgba> {
    if b.get(..4)? != b"BLP1" {
        return None;
    }
    let compression = u32_at(b, 4)?;
    let alpha_bits = u32_at(b, 8)?;
    let width = u32_at(b, 12)?;
    let height = u32_at(b, 16)?;
    let offset = u32_at(b, 28)? as usize;
    let size = u32_at(b, 28 + 64)? as usize;
    let mip = b.get(offset..offset.checked_add(size)?)?;
    let count = (width as usize).checked_mul(height as usize)?;
    if compression == 1 {
        let palette = b.get(156..156 + 1024)?;
        let indices = mip.get(..count)?;
        let alpha = mip.get(count..).unwrap_or(&[]);
        let mut pixels = Vec::with_capacity(count * 4);
        for (i, &index) in indices.iter().enumerate() {
            let p = &palette[usize::from(index) * 4..][..4];
            let a = match alpha_bits {
                8 => alpha.get(i).copied().unwrap_or(255),
                1 => if alpha.get(i / 8).is_some_and(|byte| byte >> (i % 8) & 1 == 1) { 255 } else { 0 },
                _ => 255,
            };
            pixels.extend_from_slice(&[p[2], p[1], p[0], a]);
        }
        return Some(opaque(Rgba { width, height, pixels }));
    }
    // JPEG: a shared JPEG header, then each mip's data. The channels come out as BGR.
    let header_size = u32_at(b, 156)? as usize;
    let mut jpeg = b.get(160..160 + header_size)?.to_vec();
    jpeg.extend_from_slice(mip);
    let decoded = ::image::load_from_memory_with_format(&jpeg, ::image::ImageFormat::Jpeg).ok()?.to_rgba8();
    let (width, height) = decoded.dimensions();
    let mut pixels = decoded.into_raw();
    for px in pixels.chunks_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    Some(Rgba { width, height, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tga_file(kind: u8, top_down: bool, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8, 0, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        out.extend(2u16.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.push(24);
        out.push(if top_down { 0x20 } else { 0 });
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn tga_plain_and_rle_decode_to_rgba() {
        // Two pixels, stored BGR: blue then red.
        let plain = tga_file(2, true, &[255, 0, 0, 0, 0, 255]);
        let picture = tga(&plain).unwrap();
        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.pixels, [0, 0, 255, 255, 255, 0, 0, 255]);
        // RLE: one run of 2 green pixels.
        let rle = tga_file(10, true, &[0x81, 0, 255, 0]);
        assert_eq!(tga(&rle).unwrap().pixels, [0, 255, 0, 255, 0, 255, 0, 255]);
        assert!(tga(b"short").is_none());
    }

    #[test]
    fn dxt1_block_decodes() {
        let mut file = vec![0u8; 128];
        file[..4].copy_from_slice(b"DDS ");
        file[12..16].copy_from_slice(&4u32.to_le_bytes());
        file[16..20].copy_from_slice(&4u32.to_le_bytes());
        file[80..84].copy_from_slice(&4u32.to_le_bytes());
        file[84..88].copy_from_slice(b"DXT1");
        // c0 = pure red (0xF800), c1 = black; every pixel index 0 → red.
        file.extend([0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
        let picture = dds(&file).unwrap();
        assert_eq!((picture.width, picture.height), (4, 4));
        assert!(picture.pixels.chunks(4).all(|p| p == [255, 0, 0, 255]));
    }

    #[test]
    fn blp_palette_decodes_and_unknown_files_are_rejected() {
        let mut file = b"BLP1".to_vec();
        for v in [1u32, 0, 1, 1, 4, 0] {
            file.extend(v.to_le_bytes());
        }
        let mip_at = 156 + 1024;
        let mut offsets = [0u32; 16];
        offsets[0] = mip_at as u32;
        let mut sizes = [0u32; 16];
        sizes[0] = 1;
        for v in offsets.iter().chain(sizes.iter()) {
            file.extend(v.to_le_bytes());
        }
        let mut palette = vec![0u8; 1024];
        palette[4..8].copy_from_slice(&[10, 20, 30, 0]); // BGRA
        file.extend(palette);
        file.push(1);
        let picture = blp(&file).unwrap();
        assert_eq!(picture.pixels, [30, 20, 10, 255]);
        assert!(decode("war3mapMap.blp", b"nope").is_err());
    }
}
