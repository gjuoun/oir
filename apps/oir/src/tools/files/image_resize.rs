//! The pi image pipeline for the read tool (OIR-72): decode, apply EXIF
//! orientation, normalize bmp to png, pass through images already within
//! limits, else resize (Step 4 loop) or omit as text-only.

use super::image::Format;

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

pub(crate) fn process(format: Format, data: &[u8]) -> Outcome {
    super::image_resize_impl::process(format, data)
}
