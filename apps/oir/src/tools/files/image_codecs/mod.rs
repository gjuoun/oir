//! Image codecs grouped so their lint allowances stay scoped here.
#![allow(
    clippy::bool_to_int_with_if,
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::comparison_chain,
    clippy::if_same_then_else,
    clippy::manual_div_ceil,
    clippy::manual_is_multiple_of,
    clippy::manual_midpoint,
    clippy::many_single_char_names,
    clippy::match_same_arms,
    clippy::needless_range_loop,
    clippy::never_loop,
    clippy::option_option,
    clippy::question_mark,
    clippy::similar_names,
    clippy::struct_field_names,
    clippy::too_many_arguments,
    clippy::trivially_copy_pass_by_ref
)]

pub(crate) mod image;
mod image_bmp_bits;
mod image_bmp_dec;
mod image_bmp_pix;
mod image_bmp_rle;
mod image_gif_dec;
mod image_gif_lzw;
mod image_jpeg_bits;
mod image_jpeg_dec;
mod image_jpeg_enc;
mod image_jpeg_huff;
mod image_jpeg_parse;
mod image_jpeg_tables;
pub(crate) mod image_meta;
mod image_png;
mod image_png_dec;
pub(crate) mod image_resize;
mod image_resize_impl;
mod image_rgba;
mod image_webp_bits;
mod image_webp_dec;
mod image_webp_dist;
mod image_webp_huff;
mod image_webp_vp8l;
mod image_webp_xform;
