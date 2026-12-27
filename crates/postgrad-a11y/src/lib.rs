// postgrad — derived from screenpipe (https://github.com/screenpipe/screenpipe); see LICENSE.md
//! postgrad-a11y: one-shot capture of the focused window through the macOS
//! Accessibility API.
//!
//! Derived from screenpipe's `screenpipe-a11y` crate, reduced to the single
//! thing postgrad needs: on an explicit user gesture, read the focused
//! window's app name, window title, browser URL, document path and visible
//! text in one call.
//!
//! ## Platform support
//!
//! - **macOS**: real implementation via the Accessibility (AX) APIs.
//! - **everything else**: the crate compiles, but [`create_tree_walker`]
//!   returns a stub that always yields [`TreeWalkResult::NotFound`] and the
//!   permission helpers always return `false`.
//!
//! ## Example
//!
//! ```rust,no_run
//! use postgrad_a11y::{
//!     check_accessibility_permission, create_tree_walker,
//!     request_accessibility_permission, TreeWalkResult, TreeWalkerConfig,
//! };
//!
//! if !check_accessibility_permission() {
//!     // Shows the macOS system prompt; the user grants it in System Settings.
//!     request_accessibility_permission();
//!     return;
//! }
//!
//! let walker = create_tree_walker(TreeWalkerConfig::default());
//! match walker.walk_focused_window() {
//!     Ok(TreeWalkResult::Found(snapshot)) => {
//!         println!("{} — {}", snapshot.app_name, snapshot.window_name);
//!         println!("url: {:?}", snapshot.browser_url);
//!         println!("document: {:?}", snapshot.document_path);
//!         println!("{} bytes of text", snapshot.text_content.len());
//!     }
//!     Ok(TreeWalkResult::Skipped(reason)) => println!("skipped: {reason}"),
//!     Ok(TreeWalkResult::NotFound) => println!("no focused window"),
//!     Err(error) => eprintln!("walk failed: {error}"),
//! }
//! ```

pub mod permissions;
mod platform;
pub mod tree;
pub mod window_pattern;

pub use permissions::{check_accessibility_permission, request_accessibility_permission};
pub use tree::{
    create_tree_walker, AccessibilityTreeNode, SkipReason, TreeSnapshot, TreeWalkResult,
    TreeWalkerConfig, TreeWalkerPlatform, TruncationReason,
};
