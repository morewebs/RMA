//! Pictures, small enough for a model to look at.

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage};
use serde_json::{Value, json};

const MOST_PIXELS: u32 = 1_568;
const MOST_BYTES: usize = 700 * 1024;

pub(super) struct Picture {
    /// The MCP content block.
    pub block: Value,
    /// "PNG picture, 4000 x 3000, shown at 1568 x 1176".
    pub about: String,
}

/// The kind of picture these bytes begin like, if it is one we can show.
pub(super) fn kind(bytes: &[u8]) -> Option<ImageFormat> {
    image::guess_format(bytes).ok().filter(|format| {
        matches!(
            format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
        )
    })
}

pub(super) fn show(bytes: &[u8], format: ImageFormat) -> Result<Picture, String> {
    let name = format
        .extensions_str()
        .first()
        .copied()
        .unwrap_or("")
        .to_uppercase();
    let mut picture = load(bytes, format).map_err(|error| {
        format!("It begins like a {name} picture but could not be decoded: {error}.")
    })?;
    let (width, height) = (picture.width(), picture.height());
    let about = format!("{name} picture, {width} x {height}");
    if width.max(height) <= MOST_PIXELS && bytes.len() <= MOST_BYTES {
        return Ok(Picture {
            block: block(bytes, format),
            about,
        });
    }
    if width.max(height) > MOST_PIXELS {
        picture = picture.resize(MOST_PIXELS, MOST_PIXELS, FilterType::Triangle);
    }
    let (small, format) = loop {
        if let Some(found) = encode(&picture)
            .map_err(|error| format!("The picture could not be scaled: {error}."))?
        {
            break found;
        }
        let shrink = |side: u32| (side * 3 / 4).max(1);
        picture = picture.resize(
            shrink(picture.width()),
            shrink(picture.height()),
            FilterType::Triangle,
        );
    };
    Ok(Picture {
        block: block(&small, format),
        about: format!(
            "{about}, shown at {} x {}",
            picture.width(),
            picture.height()
        ),
    })
}

fn load(bytes: &[u8], format: ImageFormat) -> image::ImageResult<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turn);
    Ok(picture)
}

/// PNG when that fits, for sharp text, else the best JPEG that does.
fn encode(picture: &DynamicImage) -> image::ImageResult<Option<(Vec<u8>, ImageFormat)>> {
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(picture.to_rgba8()).write_to(&mut png, ImageFormat::Png)?;
    if png.get_ref().len() <= MOST_BYTES {
        return Ok(Some((png.into_inner(), ImageFormat::Png)));
    }
    let flat = on_white(picture);
    for quality in [88, 75, 60] {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&flat)?;
        if jpeg.len() <= MOST_BYTES {
            return Ok(Some((jpeg, ImageFormat::Jpeg)));
        }
    }
    Ok(None)
}

/// JPEG has no transparency, and see-through parts would turn black.
fn on_white(picture: &DynamicImage) -> RgbImage {
    let picture = picture.to_rgba8();
    RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        let mix = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        Rgb([mix(r), mix(g), mix(b)])
    })
}

fn block(bytes: &[u8], format: ImageFormat) -> Value {
    json!({ "type": "image", "data": STANDARD.encode(bytes), "mimeType": format.to_mime_type() })
}
