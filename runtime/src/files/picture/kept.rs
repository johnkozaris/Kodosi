//! Small copies of pictures, made once and kept.

use std::{
    io::{BufReader, Cursor, Read as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use fast_image_resize::{FilterType, MulDiv, ResizeAlg, ResizeError, ResizeOptions, Resizer};
use image::{
    DynamicImage, GenericImageView as _, ImageDecoder as _, ImageFormat, ImageReader, Limits,
    RgbImage, Rgba, RgbaImage, codecs::jpeg::JpegEncoder, imageops::overlay, metadata::Orientation,
};
use zune_jpeg::{
    JpegDecoder, JpegScale,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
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
    let picture = decoded(bytes, COPY_SIDES[0])?;
    let paper = if picture.color().has_alpha() {
        let mut white =
            RgbaImage::from_pixel(picture.width(), picture.height(), Rgba([u8::MAX; 4]));
        overlay(&mut white, &picture, 0, 0);
        DynamicImage::from(white)
    } else {
        picture
    };
    let mut paper = DynamicImage::from(paper.into_rgb8());
    let mut copy = Vec::new();
    for side in COPY_SIDES {
        let target = fitted_size(paper.dimensions(), side);
        let smaller = fit(&mut paper, target)?;
        let picture = smaller.as_ref().unwrap_or(&paper);
        for quality in COPY_QUALITIES {
            copy.clear();
            let encoded = JpegEncoder::new_with_quality(&mut copy, quality).encode_image(picture);
            encoded.map_err(|error| unreadable(&error))?;
            if copy.len() <= most {
                return Ok(copy);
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
    let jpeg = reader.format() == Some(ImageFormat::Jpeg);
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
    let target = fitted_size((width, height), side);
    let mut picture = if jpeg && let Some(small) = reduced_jpeg(bytes, (width, height), target) {
        small
    } else {
        DynamicImage::from_decoder(decoder).map_err(|error| unreadable(&error))?
    };
    let mut picture = fit(&mut picture, target)?.unwrap_or(picture);
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// Decode fewer pixels when the JPEG transform can do part of the resizing.
/// The final dimensions and the pixel limit both refer to the original picture.
fn reduced_jpeg(
    bytes: &[u8],
    (width, height): (u32, u32),
    target: (u32, u32),
) -> Option<DynamicImage> {
    let reduction = [JpegScale::Eighth, JpegScale::Quarter, JpegScale::Half]
        .into_iter()
        .find(|scale| {
            let divisor = scale.denominator() as u32;
            width / divisor >= target.0 && height / divisor >= target.1
        })?;
    let options = DecoderOptions::default()
        .set_max_width(width as usize)
        .set_max_height(height as usize)
        .jpeg_set_max_metadata_size(0)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().ok()?;
    let (width, height) = decoder.scaled_dimensions(reduction)?;
    if decoder.output_colorspace()? != ColorSpace::RGB {
        return None;
    }
    let mut preview = RgbImage::new(width.try_into().ok()?, height.try_into().ok()?);
    decoder.decode_scaled_into(reduction, &mut preview).ok()?;
    Some(preview.into())
}

fn fit(picture: &mut DynamicImage, target: (u32, u32)) -> Result<Option<DynamicImage>> {
    resized(picture, target)
        .map_err(|error| Error::Other(format!("The picture could not be resized: {error}")))
}

/// How much smaller a picture gets. A long one keeps enough of its width, because the apps show its upper part.
fn scale((width, height): (u32, u32), side: u32) -> f64 {
    f64::from(side) / (f64::from(width) * f64::from(height)).sqrt()
}

fn fitted_size(size: (u32, u32), side: u32) -> (u32, u32) {
    let scale = scale(size, side).min(1.0);
    let scaled = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    (scaled(size.0), scaled(size.1))
}

fn resized(
    picture: &mut DynamicImage,
    target: (u32, u32),
) -> std::result::Result<Option<DynamicImage>, ResizeError> {
    if picture.dimensions() == target {
        return Ok(None);
    }
    let mut preview = DynamicImage::new(target.0, target.1, picture.color());

    let alpha = picture.color().has_alpha().then(MulDiv::new);
    if let Some(alpha) = &alpha {
        alpha.multiply_alpha_inplace(picture)?;
    }
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .use_alpha(false);
    Resizer::new().resize(picture, &mut preview, &options)?;
    if let Some(alpha) = alpha {
        alpha.divide_alpha_inplace(&mut preview)?;
    }
    Ok(Some(preview))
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
    fn a_reduced_jpeg_keeps_the_rotation_and_leaves_out_the_location() {
        let photo = super::super::fixtures::PHOTO;
        let preview = small_copy(photo, 8).expect("a preview");
        assert_eq!(size_of(&preview), Some((6, 11)));
        assert!(!preview.windows(4).any(|marker| marker == b"Exif"));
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
