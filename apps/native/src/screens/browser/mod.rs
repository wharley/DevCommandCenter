//! Screen 8: the Browser beside (or over) the conversation. The page is the
//! system's engine as a child view of the GPUI window (`wry`); the bar
//! around it is GPUI.

pub mod address;
pub mod approval;
mod approval_simulator;
mod audit;
pub mod block_page;
mod bridge;
mod context;
mod control;
mod cookies;
pub mod data_store;
mod download;
mod evidence;
mod input;
mod machine;
mod machine_input;
mod machine_overlays;
mod machine_port;
pub mod machine_view;
mod out_of_view;
pub mod layout;
#[cfg(target_os = "linux")]
// Tests never start GTK: its loop is only used outside them.
#[cfg_attr(test, allow(dead_code))]
mod linux;
pub mod page;
mod page_width;
mod popup;
mod recording;
pub mod preview_page;
mod profile;
pub mod sessions;
mod sessions_view;
mod sign_in;
mod storage_import;
pub mod surface;
mod surface_view;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_approval;
#[cfg(test)]
mod tests_evidence;
#[cfg(test)]
mod tests_out_of_view;

pub use surface::{BrowserEvent, BrowserRequest, BrowserSurface};
