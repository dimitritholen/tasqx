//! Settings as a surface: `tasqx config`/`theme` and the interactive settings
//! screen's driver, plus the typed readers (`config_*`) the daemon and the
//! dashboard consult. The resolution rules themselves live in `config` (the
//! registry) — this module is the CLI's client of them, split out of lib.rs
//! along the seam the registry-bypass fixes had just cleaned.

mod edit;
mod effective;
mod readers;
mod settings_loop;
mod sync_section;
mod theme_show;
mod themes;
mod values;
mod verb;

pub(crate) use effective::{effective_setting, warn_about_config_file};
pub(crate) use readers::{
    config_board_port, config_daemon_idle_timeout, config_detail_time_format,
    config_detail_time_format_in, config_is_enabled, config_is_enabled_now, config_mcp_add_status,
    config_otlp_port, open_configured,
};
pub(crate) use themes::{run_theme, themes_dir};
pub(crate) use verb::run_config;

#[cfg(test)]
use sync_section::sync_info;
#[cfg(test)]
pub(crate) use {
    edit::{apply_save, build_row, frame_theme, frame_theme_name, saved_summary},
    effective::{config_file_warnings_in, unknown_theme_warning},
    readers::idle_timeout_from_minutes,
    settings_loop::settings_loop,
    values::{setting_value, settings_rows, theme_pointer, unknown_key, validate_setting},
};

#[cfg(test)]
pub(crate) mod tests;
