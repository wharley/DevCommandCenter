//! Reusable building blocks. Nothing here knows about tasks, sessions or
//! projects: components take props and read only the theme.

pub mod attention;
mod badge;
mod branch_context;
mod button;
pub mod changed_files;
pub mod verdict_chip;
pub mod machine_place;
pub mod command;
mod copy_popup;
pub mod delivery_rail;
pub mod dialog;
mod feedback;
mod floating_shadow;
pub(crate) mod find_strip;
pub(crate) mod origin_strip;
mod icon;
mod kbd;
pub mod layer;
pub mod list_page;
pub mod mention_tint;
pub mod menu;
pub mod occlusion;
pub mod popover;
pub mod pulse;
mod pulse_loop;
mod resize_handle;
pub mod scrollbar;
mod surface;
mod switch;
pub mod tab_strip;
mod tabs;
mod text;
pub mod text_area;
pub mod text_input;
mod toast;
mod toggle_group;
pub mod tooltip;
pub mod trail;

pub use badge::{Badge, BadgeVariant};
pub use branch_context::branch_context;
pub use button::{Button, Size as ButtonSize, Variant as ButtonVariant};
pub use copy_popup::{SelectionItem, copy_popup, selection_bar, selection_popup};
pub use dialog::{Dialog, dialog_footer, dialog_footer_split, dialog_header, inner_radius};
pub use floating_shadow::floating_shadow;
pub use feedback::{
    Checkbox, LOOP_FRAME, Spinner, ThinkingIndicator, animated, looping, spinner,
    thinking_indicator,
};
pub use icon::Icon;
pub use kbd::{command_key, key_cap, option_key, shortcut_keys};
pub use menu::{ItemStyle, Menu, MenuAlign, MenuEntry, MenuItem};
pub use pulse_loop::{Looping, PulseSpinner, pulse_loop, pulse_spinner};
pub use resize_handle::ResizeHandle;
pub use scrollbar::ListScrollbar;
pub use surface::{card_shadow, input_fill, surface_edge};
pub use switch::{Switch, SwitchSize};
pub use tabs::Tabs;
pub use text::{Tracked, tabular_nums};
pub use text_area::{TextArea, TextAreaEvent};
pub use text_input::{TextInput, TextInputEvent};
pub use toast::{ToastKind, Toaster};
pub use toggle_group::ToggleGroup;
pub use tooltip::Tooltip;
