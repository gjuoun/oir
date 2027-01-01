//! oir — a Rust-native coding agent runtime (port of oi, Zig → Rust).
//!
//! Module layout and design: docs/architecture.md.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

/// String-named enums (strum derives): as_str is the exact serialized
/// name, parse is exact-match (unknown -> None). Types opt in by
/// deriving strum::EnumString + strum::IntoStaticStr.
pub trait NamedEnum: Into<&'static str> + std::str::FromStr + Copy {
    fn as_str(self) -> &'static str {
        self.into()
    }
    fn parse(s: &str) -> Option<Self> {
        s.parse().ok()
    }
}

impl<T: Into<&'static str> + std::str::FromStr + Copy> NamedEnum for T {}

pub mod client;
pub mod kernel;
pub mod tools;
