use std::collections::HashMap;
use std::sync::Arc;

use image::ImageReader;
use std::io::Cursor;

pub const TRANSPARENT: u16 = 0xffff;
pub const CHAR_EMPTY: u8 = 0;
pub const CHAR_UPPER: u8 = 1;
pub const CHAR_LOWER: u8 = 2;
const INSIDE_DISC: u8 = 1;
const CENTER_HOLE: u8 = 2;
const MAX_ARTWORK_BYTES: usize = 12 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtworkFrame {
    pub width: u16,
    pub height: u16,
    pub angle_radians: f64,
    pub characters: Vec<u8>,
    pub foreground: Vec<u16>,
    pub background: Vec<u16>,
    pub mask: Vec<u8>,
    pub artwork_pixels: u32,
    pub center_hole_pixels: u32,
}

impl ArtworkFrame {
    pub fn weight(&self) -> usize {
        self.characters.len()
            + self.foreground.len() * 2
            + self.background.len() * 2
            + self.mask.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropMode {
    Cover,
    Contain,
}

struct Rgb {
    r: f64,
    g: f64,
    b: f64,
}

struct SampledPixel {
    color: Option<u16>,
    inside: bool,
    center_hole: bool,
}

struct DiscGeometry {
    flags: Vec<u8>,
    normalized_x: Vec<f64>,
    normalized_y: Vec<f64>,
    shade_factor: Vec<f64>,
}

struct SamplingContext {
    crop_mode: CropMode,
    crop_size: f64,
    focal_offset_x: f64,
    focal_offset_y: f64,
    presented_height: f64,
    presented_width: f64,
    square_size: f64,
}

const BACKDROP: Rgb = Rgb {
    r: 21.0,
    g: 17.0,
    b: 13.0,
};

pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.is_empty() || bytes.len() > MAX_ARTWORK_BYTES {
        return Err("Album artwork could not be decoded.".to_owned());
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Album artwork could not be decoded.".to_owned())?;
    let image = reader
        .decode()
        .map_err(|_| "Album artwork could not be decoded.".to_owned())?
        .to_rgba8();
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return Err("Decoded artwork has invalid dimensions".to_owned());
    }
    Ok(DecodedImage {
        width,
        height,
        data: image.into_raw(),
    })
}

pub fn rasterize_vinyl(
    image: &DecodedImage,
    width: u16,
    height: u16,
    angle_radians: f64,
) -> Result<ArtworkFrame, String> {
    assert_raster_input(image, width, height)?;
    let geometry = disc_geometry(width, height);
    let sampling = sampling_context(image, width, height, CropMode::Cover);
    let cosine = angle_radians.cos();
    let sine = angle_radians.sin();
    let cell_count = usize::from(width) * usize::from(height);
    let mut characters = vec![CHAR_EMPTY; cell_count];
    let mut foreground = vec![TRANSPARENT; cell_count];
    let mut background = vec![TRANSPARENT; cell_count];
    let mut mask = vec![0u8; cell_count];
    let mut artwork_pixels = 0u32;
    let mut center_hole_pixels = 0u32;
    for row in 0..usize::from(height) {
        for column in 0..usize::from(width) {
            let top_index = row * 2 * usize::from(width) + column;
            let bottom_index = top_index + usize::from(width);
            let top = sample_disc_pixel(image, &geometry, top_index, cosine, sine, &sampling);
            let bottom = sample_disc_pixel(image, &geometry, bottom_index, cosine, sine, &sampling);
            let cell_index = row * usize::from(width) + column;
            write_half_block(
                cell_index,
                &top,
                &bottom,
                &mut characters,
                &mut foreground,
                &mut background,
            );
            mask[cell_index] = u8::from(top.inside || bottom.inside);
            if top.inside {
                artwork_pixels += 1;
            }
            if bottom.inside {
                artwork_pixels += 1;
            }
            if top.center_hole {
                center_hole_pixels += 1;
            }
            if bottom.center_hole {
                center_hole_pixels += 1;
            }
        }
    }
    Ok(ArtworkFrame {
        width,
        height,
        angle_radians: normalize_angle(angle_radians),
        characters,
        foreground,
        background,
        mask,
        artwork_pixels,
        center_hole_pixels,
    })
}

pub fn decode_artwork_color(value: u16) -> Option<(u8, u8, u8)> {
    if value == TRANSPARENT {
        return None;
    }
    let red = ((value >> 8) & 0xf) as u8 * 17;
    let green = ((value >> 4) & 0xf) as u8 * 17;
    let blue = (value & 0xf) as u8 * 17;
    Some((red, green, blue))
}

fn assert_raster_input(image: &DecodedImage, width: u16, height: u16) -> Result<(), String> {
    if image.width == 0
        || image.height == 0
        || image.data.len() != image.width as usize * image.height as usize * 4
    {
        return Err("Decoded artwork has invalid dimensions".to_owned());
    }
    if width == 0 || height == 0 {
        return Err("Artwork frame dimensions must be positive integers".to_owned());
    }
    Ok(())
}

fn sample_disc_pixel(
    image: &DecodedImage,
    geometry: &DiscGeometry,
    pixel_index: usize,
    cosine: f64,
    sine: f64,
    sampling: &SamplingContext,
) -> SampledPixel {
    let flags = geometry.flags.get(pixel_index).copied().unwrap_or(0);
    if flags == 0 {
        return SampledPixel {
            color: None,
            inside: false,
            center_hole: false,
        };
    }
    if flags & CENTER_HOLE != 0 {
        return SampledPixel {
            color: None,
            inside: false,
            center_hole: true,
        };
    }
    let normalized_x = geometry
        .normalized_x
        .get(pixel_index)
        .copied()
        .unwrap_or(0.0);
    let normalized_y = geometry
        .normalized_y
        .get(pixel_index)
        .copied()
        .unwrap_or(0.0);
    let rotated_x = cosine * normalized_x + sine * normalized_y;
    let rotated_y = -sine * normalized_x + cosine * normalized_y;
    let source = sample_artwork(
        image,
        (rotated_x + 1.0) / 2.0,
        (rotated_y + 1.0) / 2.0,
        sampling,
    );
    let shade = geometry
        .shade_factor
        .get(pixel_index)
        .copied()
        .unwrap_or(1.0);
    SampledPixel {
        color: Some(rgb_to_artwork_color(scale_rgb(source, shade))),
        inside: true,
        center_hole: false,
    }
}

fn sample_artwork(
    image: &DecodedImage,
    normalized_x: f64,
    normalized_y: f64,
    context: &SamplingContext,
) -> Rgb {
    let (source_x, source_y) = if context.crop_mode == CropMode::Contain {
        (
            ((normalized_x * context.square_size
                - (context.square_size - context.presented_width) / 2.0)
                / context.presented_width)
                * f64::from(image.width),
            ((normalized_y * context.square_size
                - (context.square_size - context.presented_height) / 2.0)
                / context.presented_height)
                * f64::from(image.height),
        )
    } else {
        (
            context.focal_offset_x + normalized_x * context.crop_size,
            context.focal_offset_y + normalized_y * context.crop_size,
        )
    };
    let x = clamp(source_x.round(), 0.0, f64::from(image.width - 1)) as usize;
    let y = clamp(source_y.round(), 0.0, f64::from(image.height - 1)) as usize;
    let offset = (y * image.width as usize + x) * 4;
    let alpha = f64::from(image.data.get(offset + 3).copied().unwrap_or(255)) / 255.0;
    Rgb {
        r: blend(
            f64::from(image.data.get(offset).copied().unwrap_or(0)),
            BACKDROP.r,
            alpha,
        ),
        g: blend(
            f64::from(image.data.get(offset + 1).copied().unwrap_or(0)),
            BACKDROP.g,
            alpha,
        ),
        b: blend(
            f64::from(image.data.get(offset + 2).copied().unwrap_or(0)),
            BACKDROP.b,
            alpha,
        ),
    }
}

fn sampling_context(
    image: &DecodedImage,
    width: u16,
    height: u16,
    crop_mode: CropMode,
) -> SamplingContext {
    let crop_size = f64::from(image.width.min(image.height));
    let scale = (f64::from(width) / f64::from(image.width))
        .min((f64::from(height) * 2.0) / f64::from(image.height));
    let presented_width = f64::from(image.width) * scale;
    let presented_height = f64::from(image.height) * scale;
    SamplingContext {
        crop_mode,
        crop_size,
        focal_offset_x: (f64::from(image.width) - crop_size) * 0.5,
        focal_offset_y: (f64::from(image.height) - crop_size) * 0.5,
        presented_height,
        presented_width,
        square_size: presented_width.max(presented_height),
    }
}

fn disc_geometry(width: u16, height: u16) -> DiscGeometry {
    let pixel_height = usize::from(height) * 2;
    let pixel_width = usize::from(width);
    let pixel_count = pixel_width * pixel_height;
    let diameter = pixel_width.min(pixel_height) as f64;
    let radius = diameter / 2.0;
    let center_x = pixel_width as f64 / 2.0;
    let center_y = pixel_height as f64 / 2.0;
    let center_hole_radius = (0.9 / radius).max(0.07);
    let mut geometry = DiscGeometry {
        flags: vec![0; pixel_count],
        normalized_x: vec![0.0; pixel_count],
        normalized_y: vec![0.0; pixel_count],
        shade_factor: vec![0.0; pixel_count],
    };
    for pixel_y in 0..pixel_height {
        for pixel_x in 0..pixel_width {
            let pixel_index = pixel_y * pixel_width + pixel_x;
            let normalized_x = (pixel_x as f64 + 0.5 - center_x) / radius;
            let normalized_y = (pixel_y as f64 + 0.5 - center_y) / radius;
            let distance = normalized_x.hypot(normalized_y);
            geometry.normalized_x[pixel_index] = normalized_x;
            geometry.normalized_y[pixel_index] = normalized_y;
            if distance > 1.0 {
                continue;
            }
            if distance <= center_hole_radius {
                geometry.flags[pixel_index] = CENTER_HOLE;
                continue;
            }
            geometry.flags[pixel_index] = INSIDE_DISC;
            let edge_shade = 1.0 - distance * distance * 0.23;
            let highlight = if normalized_x < -0.18
                && normalized_y < -0.05
                && distance > 0.42
                && distance < 0.9
            {
                1.08
            } else {
                1.0
            };
            let scanline = if pixel_y % 2 == 0 { 0.98 } else { 1.0 };
            geometry.shade_factor[pixel_index] = edge_shade * highlight * scanline;
        }
    }
    geometry
}

fn write_half_block(
    cell_index: usize,
    top: &SampledPixel,
    bottom: &SampledPixel,
    characters: &mut [u8],
    foreground: &mut [u16],
    background: &mut [u16],
) {
    characters[cell_index] = if !top.inside && !bottom.inside {
        CHAR_EMPTY
    } else if !top.inside {
        CHAR_LOWER
    } else {
        CHAR_UPPER
    };
    if let Some(color) = top.color {
        if top.inside {
            foreground[cell_index] = color;
        }
    }
    if !top.inside {
        if let Some(color) = bottom.color {
            foreground[cell_index] = color;
        }
    } else if let Some(color) = bottom.color {
        background[cell_index] = color;
    }
    if top.inside {
        if let Some(color) = top.color {
            foreground[cell_index] = color;
        }
    }
}

fn scale_rgb(color: Rgb, factor: f64) -> Rgb {
    Rgb {
        r: clamp_byte(color.r * factor),
        g: clamp_byte(color.g * factor),
        b: clamp_byte(color.b * factor),
    }
}

fn rgb_to_artwork_color(color: Rgb) -> u16 {
    let red = (clamp_byte(color.r) / 17.0).round() as u16;
    let green = (clamp_byte(color.g) / 17.0).round() as u16;
    let blue = (clamp_byte(color.b) / 17.0).round() as u16;
    (red << 8) | (green << 4) | blue
}

fn clamp_byte(value: f64) -> f64 {
    value.round().clamp(0.0, 255.0)
}

fn clamp(value: f64, minimum: f64, maximum: f64) -> f64 {
    value.clamp(minimum, maximum)
}

fn blend(foreground: f64, background: f64, alpha: f64) -> f64 {
    foreground * alpha + background * (1.0 - alpha)
}

fn normalize_angle(angle: f64) -> f64 {
    let full_turn = std::f64::consts::PI * 2.0;
    ((angle % full_turn) + full_turn) % full_turn
}

pub struct ArtworkCache<T> {
    entries: HashMap<String, T>,
    order: Vec<String>,
    capacity: usize,
    max_weight: usize,
    total_weight: usize,
    weigh: fn(&T) -> usize,
}

impl<T> ArtworkCache<T> {
    pub fn new(capacity: usize, max_weight: usize, weigh: fn(&T) -> usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: Vec::new(),
            capacity,
            max_weight,
            total_weight: 0,
            weigh,
        }
    }

    pub fn get(&mut self, key: &str) -> Option<&T> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.order.retain(|existing| existing != key);
        self.order.push(key.to_owned());
        self.entries.get(key)
    }

    pub fn insert(&mut self, key: String, value: T) {
        let weight = (self.weigh)(&value);
        if weight > self.max_weight {
            return;
        }
        if let Some(previous) = self.entries.remove(&key) {
            self.total_weight = self.total_weight.saturating_sub((self.weigh)(&previous));
            self.order.retain(|existing| existing != &key);
        }
        self.total_weight += weight;
        self.entries.insert(key.clone(), value);
        self.order.push(key);
        while self.order.len() > self.capacity || self.total_weight > self.max_weight {
            let Some(oldest) = self.order.first().cloned() else {
                break;
            };
            self.order.remove(0);
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_weight = self.total_weight.saturating_sub((self.weigh)(&removed));
            }
        }
    }
}

pub fn image_weight(image: &Arc<DecodedImage>) -> usize {
    image.data.len()
}

pub fn frame_weight(frame: &ArtworkFrame) -> usize {
    frame.weight()
}

pub const ROTATION_FRAME_COUNT: usize = 24;
pub const ROTATION_INTERVAL_MS: u64 = 180;

pub fn rotation_angle(frame_index: usize) -> f64 {
    frame_index as f64 * (std::f64::consts::PI * 2.0) / ROTATION_FRAME_COUNT as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> DecodedImage {
        DecodedImage {
            width,
            height,
            data: rgba.to_vec().repeat((width * height) as usize),
        }
    }

    #[test]
    fn vinyl_fills_the_disc_with_only_a_small_center_dot() {
        let image = solid(8, 8, [255, 0, 0, 255]);
        let frame = rasterize_vinyl(&image, 16, 8, 0.0).unwrap();
        assert_eq!(frame.mask[0], 0, "corners stay outside the disc");
        assert!(frame.center_hole_pixels > 0);
        assert!(frame.artwork_pixels > frame.center_hole_pixels * 5);
        let mut saw_red = false;
        for (foreground, background) in frame.foreground.iter().zip(frame.background.iter()) {
            for color in [*foreground, *background] {
                if let Some((red, green, blue)) = decode_artwork_color(color) {
                    if red > green && red > blue && red > 150 {
                        saw_red = true;
                    }
                }
            }
        }
        assert!(saw_red, "album art covers the vinyl face");
    }

    #[test]
    fn cache_evicts_the_least_recently_used_entry() {
        let mut cache = ArtworkCache::new(2, usize::MAX, |_| 1);
        cache.insert("a".to_owned(), 1);
        cache.insert("b".to_owned(), 2);
        assert_eq!(cache.get("a"), Some(&1));
        cache.insert("c".to_owned(), 3);
        assert!(cache.get("b").is_none());
        assert_eq!(cache.get("a"), Some(&1));
        assert_eq!(cache.get("c"), Some(&3));
    }

    #[test]
    fn decodes_a_png() {
        let mut image = image::RgbaImage::new(2, 2);
        image.put_pixel(0, 0, image::Rgba([1, 2, 3, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        let decoded = decode_image_bytes(&bytes).unwrap();
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.data[0], 1);
    }
}
