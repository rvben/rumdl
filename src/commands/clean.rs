//! Handler for the `clean` command.

use colored::*;

use rumdl_lib::config as rumdl_config;
use rumdl_lib::exit_codes::exit;

/// Handle the clean command: clear the lint cache.
pub fn handle_clean(config_path: Option<&str>, isolated: bool, inline_overrides: &[toml::Table]) {
    let cache_dir = match resolve_cache_directory(config_path, isolated, inline_overrides) {
        Ok(cache_dir) => cache_dir,
        Err(refusal) => {
            eprintln!("{}: {refusal}", "Nothing cleaned".red().bold());
            exit::tool_error();
        }
    };

    if !cache_dir.exists() {
        println!(
            "{} {} ({})",
            "No cache found at".yellow().bold(),
            cache_dir.display(),
            "nothing to clean".dimmed()
        );
        return;
    }

    let removed = match crate::cache::LintCache::new(cache_dir.clone(), true).clear() {
        Ok(removed) => removed,
        Err(e) => {
            eprintln!("{}: {}", "Error clearing cache".red().bold(), e);
            eprintln!("  Cache location: {}", cache_dir.display());
            exit::tool_error();
        }
    };

    if removed.files == 0 {
        println!(
            "{} {} ({})",
            "Cache is empty at".yellow().bold(),
            cache_dir.display(),
            "nothing to clean".dimmed()
        );
    } else {
        println!("{} {}", "Cleared cache:".green().bold(), cache_dir.display());
        println!(
            "  {} {} {} {}",
            "Removed".dimmed(),
            format_size(removed.bytes).cyan(),
            "across".dimmed(),
            format!(
                "{} {}",
                removed.files,
                crate::formatter::noun(removed.files, "file", "files")
            )
            .cyan()
        );
    }
    if std::fs::read_dir(&cache_dir).is_ok_and(|mut entries| entries.next().is_some()) {
        println!("  Kept the directory: it holds something not recognized as a cache file");
    }
}

/// Apply the inline `--config` values and return why any of them had no effect:
/// a global value of the wrong type, or a name that is not an option.
fn apply_overrides(sourced: &mut rumdl_config::SourcedConfig, inline_overrides: &[toml::Table]) -> Vec<String> {
    let known_warnings = sourced.discovery_warnings.len();
    let known_keys = sourced.unknown_keys.len();
    crate::cli_config_override::apply_inline_overrides(sourced, inline_overrides);

    let mut messages = sourced.discovery_warnings.split_off(known_warnings);
    let mut unknown = rumdl_config::SourcedConfig::default();
    unknown.unknown_keys = sourced.unknown_keys.split_off(known_keys);
    let warnings = rumdl_config::validate_config_sourced(&unknown, rumdl_config::default_registry());
    messages.extend(warnings.into_iter().map(|warning| warning.message));
    messages
}

/// Resolve cache directory with same logic as check command
fn resolve_cache_directory(
    config_path: Option<&str>,
    isolated: bool,
    inline_overrides: &[toml::Table],
) -> Result<std::path::PathBuf, crate::cache::CacheDirRefusal> {
    // Load config to get cache_dir setting
    let mut sourced = match rumdl_config::SourcedConfig::load_with_discovery(config_path, None, isolated) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {}", "Config error".red().bold(), e);
            exit::tool_error();
        }
    };

    let unusable = apply_overrides(&mut sourced, inline_overrides);

    // A value a config file could not contribute has the same effect here as it
    // has on `check`, which fills the cache at the location this resolves to. One
    // that an inline value replaces has none.
    let problems = rumdl_config::validate_config_sourced(&sourced, rumdl_config::default_registry());
    let problems = problems.iter().map(|warning| &warning.message);
    for message in sourced.discovery_warnings.iter().chain(problems) {
        eprintln!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
    }

    // Skipping an unusable value could empty a cache the user did not name.
    if !unusable.is_empty() {
        for message in unusable {
            eprintln!("{}: {message}", "Nothing cleaned".red().bold());
        }
        exit::tool_error();
    }

    // `clean` has no --cache-dir flag, so the CLI source is always absent.
    crate::cache::resolve_cache_dir(
        None,
        sourced.global.cache_dir.as_ref(),
        sourced.project_root.as_deref(),
        config_path.is_some(),
    )
}

/// Format bytes into human-readable size
fn format_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_index = 0;

    while size >= 1024.0 && unit_index < UNITS.len() - 1 {
        size /= 1024.0;
        unit_index += 1;
    }

    if unit_index == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.2} {}", size, UNITS[unit_index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_size_bytes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1), "1 B");
        assert_eq!(format_size(42), "42 B");
        assert_eq!(format_size(1023), "1023 B");
    }

    #[test]
    fn test_format_size_kilobytes() {
        assert_eq!(format_size(1024), "1.00 KB");
        assert_eq!(format_size(1536), "1.50 KB");
        assert_eq!(format_size(2048), "2.00 KB");
        assert_eq!(format_size(1024 * 10), "10.00 KB");
    }

    #[test]
    fn test_format_size_megabytes() {
        assert_eq!(format_size(1024 * 1024), "1.00 MB");
        assert_eq!(format_size(1024 * 1024 + 512 * 1024), "1.50 MB");
        assert_eq!(format_size(1024 * 1024 * 5), "5.00 MB");
    }

    #[test]
    fn test_format_size_gigabytes() {
        assert_eq!(format_size(1024 * 1024 * 1024), "1.00 GB");
        assert_eq!(format_size(1024u64 * 1024 * 1024 * 2 + 512 * 1024 * 1024), "2.50 GB");
    }

    #[test]
    fn test_format_size_terabytes() {
        assert_eq!(format_size(1024u64 * 1024 * 1024 * 1024), "1.00 TB");
        assert_eq!(format_size(1024u64 * 1024 * 1024 * 1024 * 3), "3.00 TB");
    }

    #[test]
    fn test_format_size_edge_cases() {
        // Just under next unit
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024 * 1024 - 1), "1024.00 KB");

        // Exact boundaries
        assert_eq!(format_size(1024), "1.00 KB");
        assert_eq!(format_size(1024 * 1024), "1.00 MB");
    }

    #[test]
    fn test_format_size_realistic_cache_sizes() {
        // Small cache
        assert_eq!(format_size(458), "458 B");

        // Medium cache
        assert_eq!(format_size(156_234), "152.57 KB");

        // Large cache (like the Ruff issue)
        assert_eq!(format_size(1_500_000_000), "1.40 GB");
    }
}
