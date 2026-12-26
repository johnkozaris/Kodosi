//! Small copies of pictures, made once and kept.

use std::{
    io::{BufReader, Cursor, Read as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use fast_image_resize::{FilterType, MulDiv, ResizeAlg, ResizeError, ResizeOptions, Resizer};
use image::{
    DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits, Rgba, RgbaImage,
    codecs::jpeg::JpegEncoder, imageops::overlay, metadata::Orientation,
};

use super::{MOST_FILE_BYTES, PICTURE_QUALITY};
use crate::{Error, Result};

const MOST_SESSION_BYTES: u64 = 128 * 1024 * 1024;
const MOST_DECODED_BYTES: u64 = 192 * 1024 * 1024;
const SMALL: &str = "small";
/// The sides and the qualities of a copy that has to be small, the best first.
const COPY_SIDES: [u32; 4] = [1080, 820, 600, 420];
const COPY_QUALITIES: [u8; 3] = [78, 62, 45];

static MAKING: [Mutex<()>; 2] = [const { Mutex::new(()) }; 2];

pub(crate) fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    let turned = matches!(
        decoder.orientation(),
        Ok(Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH)
    );
    Some(if turned {
        (height, width)
    } else {
        (width, height)
    })
}

/// How large the picture in this file is.
pub(crate) fn size_at(file: &Path) -> Option<(u32, u32)> {
    size_of(&read(file).ok()?)
}

pub(crate) fn small_copy(bytes: &[u8], side: u32) -> Result<Vec<u8>> {
    let picture = decoded(bytes, side)?;
    let mut copy = Cursor::new(Vec::new());
    if picture.color().has_alpha() {
        let rgba = picture.into_rgba8();
        if rgba.pixels().any(|pixel| pixel.0[3] < u8::MAX) {
            rgba.write_to(&mut copy, ImageFormat::Png)
        } else {
            JpegEncoder::new_with_quality(&mut copy, PICTURE_QUALITY).encode_image(&rgba)
        }
    } else {
        JpegEncoder::new_with_quality(&mut copy, PICTURE_QUALITY).encode_image(&picture.into_rgb8())
    }
    .map_err(|error| unreadable(&error))?;
    Ok(copy.into_inner())
}

/// The picture as it is, or its best copy that has at most so many bytes. That has a white ground.
pub(crate) fn copy_within(bytes: &[u8], most: usize) -> Result<Vec<u8>> {
    if bytes.len() <= most {
        return Ok(bytes.to_vec());
    }
    let picture = decoded(bytes, COPY_SIDES[0])?.into_rgba8();
    let mut paper = RgbaImage::from_pixel(picture.width(), picture.height(), Rgba([u8::MAX; 4]));
    overlay(&mut paper, &picture, 0, 0);
    let paper = DynamicImage::from(paper);
    for side in COPY_SIDES {
        let picture = fit(DynamicImage::from(paper.to_rgb8()), side)?;
        for quality in COPY_QUALITIES {
            let mut copy = Cursor::new(Vec::new());
            let encoded = JpegEncoder::new_with_quality(&mut copy, quality).encode_image(&picture);
            encoded.map_err(|error| unreadable(&error))?;
            if copy.get_ref().len() <= most {
                return Ok(copy.into_inner());
            }
        }
    }
    Err(Error::Other(format!(
        "The picture has no copy with {most} bytes."
    )))
}

/// The picture with no more pixels than a square of this side, the right way up.
fn decoded(bytes: &[u8], side: u32) -> Result<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| unreadable(&error))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MOST_DECODED_BYTES / 4 {
        return Err(Error::Other(format!(
            "The picture has more pixels than Kodosi decodes: {width} by {height}."
        )));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = DynamicImage::from_decoder(decoder).map_err(|error| unreadable(&error))?;
    let mut picture = fit(picture, side)?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

fn fit(picture: DynamicImage, side: u32) -> Result<DynamicImage> {
    resized(picture, side)
        .map_err(|error| Error::Other(format!("The picture could not be resized: {error}")))
}

/// How much smaller a picture gets. A long one keeps enough of its width, because the apps show its upper part.
fn scale((width, height): (u32, u32), side: u32) -> f64 {
    f64::from(side) / (f64::from(width) * f64::from(height)).sqrt()
}

fn resized(mut picture: DynamicImage, side: u32) -> std::result::Result<DynamicImage, ResizeError> {
    let scale = scale((picture.width(), picture.height()), side);
    if scale >= 1.0 {
        return Ok(picture);
    }
    let scaled = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    let mut preview = DynamicImage::new(
        scaled(picture.width()),
        scaled(picture.height()),
        picture.color(),
    );

    let alpha = picture.color().has_alpha().then(MulDiv::new);
    if let Some(alpha) = &alpha {
        alpha.multiply_alpha_inplace(&mut picture)?;
    }
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .use_alpha(false);
    Resizer::new().resize(&picture, &mut preview, &options)?;
    if let Some(alpha) = alpha {
        alpha.divide_alpha_inplace(&mut preview)?;
    }
    Ok(preview)
}

fn unreadable(error: &image::ImageError) -> Error {
    Error::Other(format!("The picture could not be decoded: {error}"))
}

fn small_file(folder: &Path, original: PathBuf, name: &str, side: u32) -> Result<PathBuf> {
    let small = folder.join(SMALL).join(name);
    if small.is_file() {
        return Ok(small);
    }
    let file = std::fs::File::open(&original).map_err(missing)?;
    let header = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    if header.format() != Some(ImageFormat::WebP)
        && header
            .into_dimensions()
            .is_ok_and(|size| scale(size, side) >= 1.0)
    {
        return Ok(original);
    }
    let content = name.trim_start_matches("picture-");
    let slot = usize::from(content.bytes().next().unwrap_or_default()) % MAKING.len();
    let _making = MAKING[slot].lock().unwrap_or_else(PoisonError::into_inner);
    if small.is_file() {
        return Ok(small);
    }
    let copy = small_copy(&read(&original)?, side)?;
    kodosi_os::fs::create_private_dir(&folder.join(SMALL))?;
    kodosi_os::fs::write_private(&small, &copy)?;
    keep_within(folder, &small);
    Ok(small)
}

pub(crate) fn part(
    folder: &Path,
    sent: Option<&Path>,
    name: &str,
    small: Option<u32>,
    offset: u64,
    most: usize,
) -> Result<(Vec<u8>, u64)> {
    use std::io::{Seek as _, SeekFrom};
    if !super::is_picture_name(name) {
        return Err(Error::NotFound);
    }
    let original = std::iter::once(folder)
        .chain(sent)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| folder.join(name));
    let file = match small {
        Some(side) => small_file(folder, original, name, side)?,
        None => original,
    };
    if offset == 0 {
        super::mark_used(&file);
    }
    let mut opened = std::fs::File::open(&file).map_err(missing)?;
    let total = opened.metadata()?.len();
    opened.seek(SeekFrom::Start(offset.min(total)))?;
    let mut bytes = Vec::with_capacity(most.min(usize::try_from(total).unwrap_or(most)));
    opened.take(most as u64).read_to_end(&mut bytes)?;
    Ok((bytes, total))
}

pub(crate) fn read(file: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .map_err(missing)?
        .take(MOST_FILE_BYTES as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn missing(error: std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::NotFound => Error::NotFound,
        _ => Error::Io(error),
    }
}

pub(crate) fn keep_within(folder: &Path, kept: &Path) {
    super::keep_within(
        &[folder.to_path_buf(), folder.join(SMALL)],
        MOST_SESSION_BYTES,
        kept,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, see_through: bool) -> Vec<u8> {
        let mut picture =
            image::RgbaImage::from_pixel(width, height, image::Rgba([40, 90, 200, 255]));
        if see_through {
            picture.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        }
        let mut bytes = Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, ImageFormat::Png)
            .expect("a PNG");
        bytes.into_inner()
    }

    #[test]
    fn a_picture_that_claims_more_pixels_than_kodosi_decodes_has_no_small_copy() {
        let mut huge = png(1, 1, false);
        huge[16..24].copy_from_slice(&[0, 0, 0x80, 0, 0, 0, 0x80, 0]);
        let checked = super::super::metadata::crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&checked.to_be_bytes());
        assert_eq!(size_of(&huge), Some((0x8000, 0x8000)));
        let Err(Error::Other(why)) = small_copy(&huge, 512) else {
            panic!("a picture past the limit has no copy");
        };
        assert!(why.contains("more pixels"), "{why}");
    }
}
