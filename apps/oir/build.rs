//! Build script (SIZE): link-time flags for the release oir binary.
//!
//! - `-z pack-relative-relocs` (RELR) packs the relative relocations into a
//!   compact DT_RELR table instead of 24-byte `.rela.dyn` entries (~100 KB).
//!   DT_RELR needs glibc >= 2.36 loaders (and binutils >= 2.38) to load the
//!   binary; older glibc ignores the table and fails with "unsupported
//!   version" or a relocation error.
//! - `--no-eh-frame-hdr` drops the binary-search index over `.eh_frame`
//!   (~79 KB); the release profile is `panic = "immediate-abort"`, so no
//!   unwinder ever reads it. The linker wrapper configured in
//!   `.cargo/config.toml` additionally removes the `.eh_frame` section
//!   itself from the linked release binary.
//!
//! Both flags are emitted for the release profile on the linux-gnu target
//! only: debug/test builds keep `panic = "unwind"`, and libgcc's unwinder
//! needs the `.eh_frame_hdr` / PT_GNU_EH_FRAME index to find FDEs (without it
//! a panicking test aborts with "failed to initiate panic, error 5"); other
//! targets may use a different linker that does not accept GNU-ld flags.
fn main() {
    let release = std::env::var("PROFILE").as_deref() == Ok("release");
    let linux_gnu = std::env::var("TARGET").as_deref() == Ok("x86_64-unknown-linux-gnu");
    if release && linux_gnu {
        println!("cargo:rustc-link-arg=-Wl,-z,pack-relative-relocs");
        println!("cargo:rustc-link-arg=-Wl,--no-eh-frame-hdr");
    }
}
