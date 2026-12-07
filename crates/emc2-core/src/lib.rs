#![forbid(unsafe_code)]
//! Pure domain types, classification, search, sanitization, privacy and workspace models for Emc².

pub mod compose_content;
pub mod content;
pub mod fixtures;
pub mod forward;
pub mod ical;
pub mod inbox_autopilot;
pub mod inbox_tabs;
pub mod notifications;
pub mod opencode;
pub mod privacy;
pub mod rules;
pub mod search;
pub mod sorting;
pub mod themes;
pub mod types;
pub mod updates;
pub mod workspace;

pub use compose_content::*;
pub use content::*;
pub use fixtures::*;
pub use ical::*;
pub use inbox_autopilot::*;
pub use inbox_tabs::*;
pub use notifications::*;
pub use opencode::*;
pub use privacy::*;
pub use rules::*;
pub use search::*;
pub use sorting::*;
pub use themes::*;
pub use types::*;
pub use updates::*;
pub use workspace::*;
