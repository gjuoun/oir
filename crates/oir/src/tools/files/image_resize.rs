//! The pi image pipeline for the read tool (OIR-72): decode, apply EXIF
//! orientation, normalize bmp to png, pass through images already within
//! limits, else resize (Step 4 loop) or omit as text-only.
//!
//! With the `image` feature disabled the pipeline is replaced by an omit
//! stub so images read as text-only.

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
    #[cfg_attr(not(feature = "image"), allow(dead_code))]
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

#[cfg(feature = "image")]
pub(crate) fn process(format: Format, data: &[u8]) -> Outcome {
    super::image_resize_impl::process(format, data)
}

/// With the `image` feature disabled every sniffed image is omitted as
/// text-only, matching the unsupported-conversion wording.
#[cfg(not(feature = "image"))]
pub(crate) fn process(_format: Format, _data: &[u8]) -> Outcome {
    Outcome::Omit {
        reason: OmitReason::Convert,
    }
}
