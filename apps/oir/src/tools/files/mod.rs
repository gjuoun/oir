//! read / write / edit / bash (owner: OIR-15 / M1-T4).

mod bash;
mod capture;
mod edit;
mod image_codecs;
mod media_read;
mod path;
mod read;
mod read_window;
mod write;

/// Document extensions `read` refuses (agent-engine `DOCUMENT_EXTS`).
pub(crate) const DOCUMENT_EXTS: &[&str] = &[
    "pdf", "doc", "docx", "ppt", "pptx", "odp", "xls", "xlsx", "ods", "odt", "rtf", "epub",
];

/// Files larger than 50 MiB are refused (agent-engine `MAX_FILE_BYTES`).
pub(crate) const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[cfg(test)]
pub(crate) use bash::blocking_timeout_ms;
pub(crate) use bash::{bash, exit_code};
pub(crate) use capture::Capture;
pub(crate) use edit::edit;
pub(crate) use image_codecs::{image, image_resize};
pub(crate) use media_read::media_read;
pub(crate) use read::read;
pub(crate) use write::write;
