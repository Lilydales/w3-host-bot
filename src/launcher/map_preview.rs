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
            if name == CANDIDATES[0] {
                // A custom preview is shown as the map maker drew it.
                return Ok(picture);
            }
            // The minimap: like the game's lobby, add the start locations, gold mines
            // and neutral buildings listed in war3map.mmp (if the map has one).
            let icons = ghost_reforged::w3c_patch::read_member(&data, ICONS)
                .map(|b| minimap_icons(&b))
                .unwrap_or_default();
            return Ok(with_icons(picture, &icons));
        }
    }
    Err(if found {
        "This map's preview image is in a format that cannot be shown.".into()
    } else {
        "This map has no preview image.".into()
    })
}

/// The minimap icon list written by the World Editor.
const ICONS: &str = "war3map.mmp";
/// The minimap is drawn on at least this many pixels per side, so icons stay crisp.
const ICON_CANVAS: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Gold,
    NeutralBuilding,
    StartLocation,
}

/// One icon from `war3map.mmp`: position on a 256×256 grid and its colour (RGBA).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Icon {
    kind: IconKind,
    x: u32,
    y: u32,
    rgba: [u8; 4],
}

/// `war3map.mmp`: u32 version, u32 count, then count × (u32 kind, u32 x, u32 y, BGRA).
/// Unknown kinds are skipped; a damaged file gives no icons.
fn minimap_icons(b: &[u8]) -> Vec<Icon> {
    let Some(count) = u32_at(b, 4) else { return Vec::new() };
    let mut icons = Vec::new();
    for i in 0..count.min(1024) as usize {
        let at = 8 + i * 16;
        let (Some(kind), Some(x), Some(y), Some(c)) = (u32_at(b, at), u32_at(b, at + 4), u32_at(b, at + 8), b.get(at + 12..at + 16))
        else {
            break;
        };
        let kind = match kind {
            0 => IconKind::Gold,
            1 => IconKind::NeutralBuilding,
            2 => IconKind::StartLocation,
            _ => continue,
        };
        if x < 256 && y < 256 {
            icons.push(Icon { kind, x, y, rgba: [c[2], c[1], c[0], 255] });
        }
    }
    icons
}

/// Enlarges a small minimap (nearest pixel) and draws the icons on it.
fn with_icons(picture: Rgba, icons: &[Icon]) -> Rgba {
    if icons.is_empty() {
        return picture;
    }
    let scale = (ICON_CANVAS / picture.width.max(picture.height).max(1)).max(1);
    let mut out = upscale(&picture, scale);
    let unit = out.width.min(out.height) as f32 / 256.0;
    for icon in icons {
        let cx = (icon.x as f32 + 0.5) * out.width as f32 / 256.0;
        let cy = (icon.y as f32 + 0.5) * out.height as f32 / 256.0;
        match icon.kind {
            IconKind::StartLocation => {
                disc(&mut out, cx, cy, 5.5 * unit, [0, 0, 0, 255]);
                disc(&mut out, cx, cy, 4.5 * unit, icon.rgba);
            }
            IconKind::Gold => {
                square(&mut out, cx, cy, 3.0 * unit, [0, 0, 0, 255]);
                square(&mut out, cx, cy, 2.2 * unit, [255, 204, 0, 255]);
            }
            IconKind::NeutralBuilding => {
                square(&mut out, cx, cy, 3.0 * unit, [0, 0, 0, 255]);
                square(&mut out, cx, cy, 2.2 * unit, [230, 230, 230, 255]);
            }
        }
    }
    out
}

fn upscale(picture: &Rgba, scale: u32) -> Rgba {
    if scale <= 1 {
        return picture.clone();
    }
    let (w, h) = (picture.width * scale, picture.height * scale);
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let row = (y / scale) * picture.width;
        for x in 0..w {
            let s = ((row + x / scale) * 4) as usize;
            pixels.extend_from_slice(&picture.pixels[s..s + 4]);
        }
    }
    Rgba { width: w, height: h, pixels }
}

fn paint(picture: &mut Rgba, cx: f32, cy: f32, reach: f32, colour: [u8; 4], inside: impl Fn(f32, f32) -> bool) {
    let (w, h) = (picture.width as i64, picture.height as i64);
    let (x0, x1) = (((cx - reach).floor() as i64).max(0), ((cx + reach).ceil() as i64).min(w - 1));
    let (y0, y1) = (((cy - reach).floor() as i64).max(0), ((cy + reach).ceil() as i64).min(h - 1));
    for y in y0..=y1 {
        for x in x0..=x1 {
            if inside(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy) {
                let at = ((y * w + x) * 4) as usize;
                picture.pixels[at..at + 4].copy_from_slice(&colour);
            }
        }
    }
}

fn disc(picture: &mut Rgba, cx: f32, cy: f32, radius: f32, colour: [u8; 4]) {
    paint(picture, cx, cy, radius, colour, |dx, dy| dx * dx + dy * dy <= radius * radius);
}

fn square(picture: &mut Rgba, cx: f32, cy: f32, half: f32, colour: [u8; 4]) {
    paint(picture, cx, cy, half, colour, |dx, dy| dx.abs() <= half && dy.abs() <= half);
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
    fn minimap_icons_are_read_and_drawn() {
        // Direct Strike 6.5.13f: red start location at (206, 101), a gold mine, an unknown kind.
        let mut mmp = Vec::new();
        for v in [0u32, 3] {
            mmp.extend(v.to_le_bytes());
        }
        for (kind, x, y, bgra) in [(2u32, 206u32, 101u32, [3u8, 3, 255, 255]), (0, 10, 20, [0, 0, 0, 0]), (9, 1, 1, [0; 4])] {
            for v in [kind, x, y] {
                mmp.extend(v.to_le_bytes());
            }
            mmp.extend(bgra);
        }
        mmp.extend([1, 2, 3]); // trailing junk is ignored
        let icons = minimap_icons(&mmp);
        assert_eq!(icons.len(), 2);
        assert_eq!(icons[0], Icon { kind: IconKind::StartLocation, x: 206, y: 101, rgba: [255, 3, 3, 255] });
        assert_eq!(icons[1].kind, IconKind::Gold);
        assert!(minimap_icons(b"bad").is_empty());

        let base = Rgba { width: 256, height: 256, pixels: vec![0, 0, 128, 255].repeat(256 * 256) };
        let drawn = with_icons(base.clone(), &icons);
        assert_eq!((drawn.width, drawn.height), (512, 512));
        let at = |x: u32, y: u32| drawn.pixels[((y * 512 + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(413, 203), [255, 3, 3, 255]); // centre of the red start location
        assert_eq!(at(21, 41), [255, 204, 0, 255]); // gold mine
        assert_eq!(at(300, 300), [0, 0, 128, 255]); // untouched water
        assert_eq!(with_icons(base.clone(), &[]), base);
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
