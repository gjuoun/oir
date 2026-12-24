//! The pi image pipeline for the read tool (OIR-72): decode, apply EXIF
//! orientation, normalize bmp to png, pass through images already within
//! limits, else resize (Step 4 loop) or omit as text-only.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageError, ImageFormat, ImageReader};

use super::image::{Format, MAX_BASE64_BYTES, MAX_H, MAX_PIXELS, MAX_W};
use super::image_meta;

/// Why an image was omitted; the text lines are pi's, split per OIR-72
/// answers: conversion failures and resize failures read differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OmitReason {
    Convert,
    Resize,
}

impl OmitReason {
    pub(crate) fn line(self) -> &'static str {
        match self {
            OmitReason::Convert => {
                "[Image omitted: could not be converted to a supported inline image format.]"
            }
            OmitReason::Resize => {
                "[Image omitted: could not be resized below the inline image size limit.]"
            }
        }
    }
}

/// The result of processing one sniffed image.
pub(crate) enum Outcome {
    Send {
        media_type: &'static str,
        data: Vec<u8>,
        displayed: (u32, u32),
        hints: Vec<String>,
    },
    Omit {
        reason: OmitReason,
    },
}

fn b64_len(n: usize) -> usize {
    n.div_ceil(3) * 4
}

fn fits(encoded_len: usize) -> bool {
    b64_len(encoded_len) < MAX_BASE64_BYTES
}

fn omit(reason: OmitReason) -> Outcome {
    Outcome::Omit { reason }
}

/// Process sniffed image bytes the pi way (see module doc). The pixel
/// guard runs on header dimensions before any decode allocation.
pub(crate) fn process(format: Format, data: &[u8]) -> Outcome {
    if let Some((w, h)) = image_meta::dimensions(format, data)
        && u64::from(w) * u64::from(h) > MAX_PIXELS
    {
        return omit(OmitReason::Resize);
    }
    let orient = image_meta::orientation(format, data);
    let Ok(decoded) = decode(format, data) else {
        return omit(if format == Format::Bmp {
            OmitReason::Convert
        } else {
            OmitReason::Resize
        });
    };
    let oriented = apply_orientation(decoded, orient);
    let (ow, oh) = oriented.dimensions();
    let converted_from = if format == Format::Bmp {
        Some(format.media_type())
    } else {
        None
    };
    // Passthrough: untouched bytes iff not converted, upright, within
    // the dimension limits and the base64 limit (pi in-process path).
    if converted_from.is_none() && orient == 1 && ow <= MAX_W && oh <= MAX_H && fits(data.len()) {
        return Outcome::Send {
            media_type: format.media_type(),
            data: data.to_vec(),
            displayed: (ow, oh),
            hints: Vec::new(),
        };
    }
    // EXIF-only fix within limits: re-encode lossless so the model sees
    // the oriented pixels (OIR-72 deviation from pi passthrough).
    if converted_from.is_none()
        && orient != 1
        && ow <= MAX_W
        && oh <= MAX_H
        && let Ok(bytes) = encode_png(&oriented)
        && fits(bytes.len())
    {
        return Outcome::Send {
            media_type: Format::Png.media_type(),
            data: bytes,
            displayed: (ow, oh),
            hints: Vec::new(),
        };
    }
    // bmp always converts; within limits the PNG encoding is the send.
    if format == Format::Bmp && ow <= MAX_W && oh <= MAX_H {
        match encode_png(&oriented) {
            Ok(bytes) if fits(bytes.len()) => {
                return Outcome::Send {
                    media_type: Format::Png.media_type(),
                    hints: vec![conversion_hint("image/bmp", "image/png")],
                    data: bytes,
                    displayed: (ow, oh),
                };
            }
            _ => {}
        }
    }
    match resize_loop(&oriented, (ow, oh), converted_from) {
        Some(send) => send,
        None => omit(OmitReason::Resize),
    }
}

fn conversion_hint(from: &str, to: &str) -> String {
    format!("[Image converted from {from} to {to}.]")
}

fn decode(format: Format, data: &[u8]) -> Result<DynamicImage, ImageError> {
    let fmt = match format {
        Format::Png => ImageFormat::Png,
        Format::Jpeg => ImageFormat::Jpeg,
        Format::Gif => ImageFormat::Gif,
        Format::Webp => ImageFormat::WebP,
        Format::Bmp => ImageFormat::Bmp,
    };
    ImageReader::with_format(Cursor::new(data), fmt).decode()
}

/// pi applyExifOrientation mapping on DynamicImage primitives.
/// rotate90 is clockwise, matching pi's rotate90 pixel shuffle.
fn apply_orientation(img: DynamicImage, orientation: u8) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, ImageError> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png)?;
    Ok(buf.into_inner())
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Option<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
    enc.encode_image(img).ok()?;
    Some(buf.into_inner())
}

fn scaled_round(dim: u32, limit: u32, orig_dim: u32) -> u32 {
    // Math.round(dim * limit / orig_dim) in integers, minimum 1.
    let num = 2 * u64::from(dim) * u64::from(limit) + u64::from(orig_dim);
    let den = 2 * u64::from(orig_dim);
    u32::try_from((num / den).max(1)).unwrap_or(1)
}

fn clamp_target(w: u32, h: u32) -> (u32, u32) {
    let (mut tw, mut th) = (w, h);
    if tw > MAX_W {
        th = scaled_round(th, MAX_W, tw);
        tw = MAX_W;
    }
    if th > MAX_H {
        tw = scaled_round(tw, MAX_H, th);
        th = MAX_H;
    }
    (tw.max(1), th.max(1))
}

fn dimension_hint(original: (u32, u32), displayed: (u32, u32)) -> String {
    let scale = f64::from(original.0) / f64::from(displayed.0);
    format!(
        "[Image: original {}x{}, displayed at {}x{}. Multiply coordinates by {scale:.2} to map to original image.]",
        original.0, original.1, displayed.0, displayed.1
    )
}

/// pi candidate loop: per round try PNG and JPEG qualities deduped in
/// pi order [80, 85, 70, 55, 40], preferring the smaller of PNG and the
/// q80 JPEG, then the remaining qualities; shrink x0.75 until 1x1.
fn resize_loop(
    img: &DynamicImage,
    original: (u32, u32),
    converted_from: Option<&'static str>,
) -> Option<Outcome> {
    use image::imageops::FilterType;
    let mut qualities: Vec<u8> = Vec::new();
    for q in [super::image::JPEG_QUALITY, 85, 70, 55, 40] {
        if !qualities.contains(&q) {
            qualities.push(q);
        }
    }
    let (mut tw, mut th) = clamp_target(original.0, original.1);
    loop {
        let resized = if (tw, th) == original {
            img.clone()
        } else {
            img.resize_exact(tw, th, FilterType::Lanczos3)
        };
        let png = encode_png(&resized).ok();
        let mut jpegs: Vec<Vec<u8>> = Vec::new();
        for q in &qualities {
            match encode_jpeg(&resized, *q) {
                Some(bytes) => jpegs.push(bytes),
                None => jpegs.push(Vec::new()),
            }
        }
        // Preferred order: smaller of PNG vs first JPEG, then the rest.
        let mut order: Vec<(&'static str, Vec<u8>)> = Vec::new();
        let mut rest: Vec<&Vec<u8>> = jpegs.iter().skip(1).collect();
        if let Some(png_bytes) = &png {
            if let Some(first) = jpegs.first() {
                if !first.is_empty() && first.len() < png_bytes.len() {
                    order.push(("image/jpeg", first.clone()));
                    order.push(("image/png", png_bytes.clone()));
                } else {
                    order.push(("image/png", png_bytes.clone()));
                    if !first.is_empty() {
                        order.push(("image/jpeg", first.clone()));
                    }
                }
            } else {
                order.push(("image/png", png_bytes.clone()));
            }
        } else if let Some(first) = jpegs.first()
            && !first.is_empty()
        {
            order.push(("image/jpeg", first.clone()));
        }
        for bytes in rest.drain(..) {
            if !bytes.is_empty() {
                order.push(("image/jpeg", bytes.clone()));
            }
        }
        for (media_type, bytes) in order {
            if fits(bytes.len()) {
                let mut hints = Vec::new();
                if let Some(from) = converted_from
                    && from != media_type
                {
                    hints.push(conversion_hint(from, media_type));
                }
                hints.push(dimension_hint(original, (tw, th)));
                return Some(Outcome::Send {
                    media_type,
                    data: bytes,
                    displayed: (tw, th),
                    hints,
                });
            }
        }
        if tw == 1 && th == 1 {
            return None;
        }
        let nw = if tw == 1 { 1 } else { ((tw * 3) / 4).max(1) };
        let nh = if th == 1 { 1 } else { ((th * 3) / 4).max(1) };
        if (nw, nh) == (tw, th) {
            return None;
        }
        tw = nw;
        th = nh;
    }
}
