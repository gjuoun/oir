//! read / write / edit / bash (owner: OIR-15 / M1-T4).

mod bash;
mod capture;
pub(crate) mod image;
#[cfg(feature = "image")]
pub(crate) mod image_meta;
pub(crate) mod image_resize;
#[cfg(feature = "image")]
mod image_resize_impl;
mod path;
mod read;
mod write;

pub(crate) use bash::{bash, exit_code};
pub(crate) use capture::Capture;
pub(crate) use read::read;
pub(crate) use write::{edit, write};
