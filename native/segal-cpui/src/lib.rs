//! Segal design system redesigned for CPUI.
//!
//! This crate maps ASTAROT's Dark Studio visual language (`DESIGN.md`) onto CPUI's
//! immediate-mode primitives using a two-layer design:
//!
//! 1. [`SegalTheme`] holds ASTAROT's full palette, typography scale, spacing, radii, and
//!    motion tokens and projects the core semantic subset onto [`cpui::Theme`] via
//!    [`SegalTheme::to_cpui_theme`] so built-in CPUI widgets stay visually aligned.
//! 2. [`fonts`] configures explicit Japanese-first font stacks for [`cpui::Options::fonts`],
//!    led by the app's own font, while keeping the font source strategy swappable (OS fonts,
//!    bundled font bytes, or custom file path).
//! 3. [`components`] provides Segal-specific layout primitives built on CPUI containers
//!    (setting groups, responsive setting rows that stack below 700 logical px, and status
//!    readouts), while deferring complex interactive/IME/AccessKit widgets to CPUI's built-ins.
//! 4. [`title_bar`] draws the title bar and border of a window without the system's decorations.
//! 5. [`themes`] derives the palette of a theme from its two colors: the presets and the user's
//!    own, as the shipping UI does.
//! 6. [`widgets`] gives CPUI's tabs, sidebar, combobox, dialogs, toasts and progress bar Segal's
//!    colors and sizes, each through a theme scoped to that widget.

mod color;
#[cfg(test)]
mod rules;
pub mod components;
pub mod fonts;
pub mod themes;
pub mod title_bar;
pub mod tokens;
pub mod widgets;

pub use components::{
    NARROW_BREAKPOINT, ReadoutTone, RowDescription, lead_description, restart_offer, section_header, setting_group,
    setting_row, setting_row_label_width, setting_row_with_focus, setting_row_with_lead, status_readout,
};
pub use fonts::{
    DEFAULT_LINUX_UI_FONTS, DEFAULT_MACOS_UI_FONTS, DEFAULT_MONO_FONTS, DEFAULT_WINDOWS_UI_FONTS,
    FontConfig, FontStrategy, PRESET_JAPANESE_FAMILIES, PackagedFont, chosen_family, packaged_font,
};
pub use themes::{CUSTOM_PRESET, DEFAULT_PRESET, PRESETS, ThemeColors, ThemePreset};
pub use title_bar::{
    TITLE_BAR_BUTTON_WIDTH_BASE, TITLE_BAR_HEIGHT_BASE, TitleBarActions, TitleBarButton,
    TitleBarConfig, TitleBarLabels, TitleBarMetrics, TitleBarPointer, TitleBarState, window_border_color,
    window_frame,
};
pub use tokens::{
    SegalMotion, SegalPalette, SegalRadii, SegalScale, SegalSpacing, SegalTheme, SegalTypography, Step,
    UI_SCALING_MAX, UI_SCALING_MIN, contrast_ratio, tint_over,
};
pub use widgets::{
    ConfirmDialog, DangerButton, SIDEBAR_COMPACT_WIDTH_BASE, SIDEBAR_WIDTH_BASE, SidebarEntry, SwitchOptions,
    ToastPlacement, ToastTone,
    combobox, confirm_dialog, danger_button, danger_theme, dialog, focus_when_shown, fold, group, idle_danger_theme, place_toasts, progress,
    scaled_switch, separator, sidebar, sidebar_action, sidebar_compact_width, sidebar_entry, sidebar_group,
    sidebar_group_rule, sidebar_item, sidebar_width, tab_panel, tabs, toast,
};
