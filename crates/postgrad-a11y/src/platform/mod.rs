// postgrad — derived from screenpipe (https://github.com/screenpipe/screenpipe); see LICENSE.md
//! Platform-specific helpers. Only macOS has an implementation.

#[cfg(target_os = "macos")]
pub(crate) mod macos;
