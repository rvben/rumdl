//! Handler for the `explain` command.

use colored::*;

use rumdl_lib::config as rumdl_config;
use rumdl_lib::exit_codes::exit;

/// Both CLI commands use the rule pages shipped with this binary.
pub(super) fn documentation(code: &str) -> &'static str {
    macro_rules! pages {
        ($($number:literal),+ $(,)?) => {
            match code {
                $(concat!("MD", $number) => include_str!(concat!("../../docs/md", $number, ".md")),)+
                _ => {
                    eprintln!("Missing embedded documentation for {code}.");
                    exit::tool_error();
                }
            }
        };
    }

    pages!(
        "001", "003", "004", "005", "007", "009", "010", "011", "012", "013", "014", "018", "019", "020", "021", "022",
        "023", "024", "025", "026", "027", "028", "029", "030", "031", "032", "033", "034", "035", "036", "037", "038",
        "039", "040", "041", "042", "043", "044", "045", "046", "047", "048", "049", "050", "051", "052", "053", "054",
        "055", "056", "057", "058", "059", "060", "061", "062", "063", "064", "065", "066", "067", "068", "069", "070",
        "071", "072", "073", "074", "075", "076", "077", "078", "079", "080", "081", "082", "083", "084", "085", "086",
        "087", "088", "089", "090", "091", "092", "093", "094", "095", "096", "097", "098", "099", "100", "101", "102",
    )
}

/// Handle the explain command: show detailed rule documentation.
pub fn handle_explain(rule_query: &str) {
    let default_config = rumdl_config::Config::default();
    let all_rules = rumdl_lib::rules::all_rules(&default_config);

    // Find the rule
    let rule_query_upper = rule_query.to_ascii_uppercase();
    let resolved_rule_query = rumdl_config::resolve_rule_name(rule_query);
    let found = all_rules.iter().find(|r| {
        r.name().eq_ignore_ascii_case(&resolved_rule_query)
            || r.name().eq_ignore_ascii_case(&rule_query_upper)
            || r.name().replace("MD", "") == rule_query_upper.replace("MD", "")
    });

    let Some(rule) = found else {
        eprintln!("{}: Rule '{}' not found.", "Error".red().bold(), rule_query);
        eprintln!("\nUse 'rumdl rule' to see all available rules.");
        exit::tool_error();
    };

    let rule_name = rule.name();
    let page = documentation(rule_name);
    println!("{}", format!("{} - {}", rule_name, rule.description()).bold());
    println!();

    // The heading above replaces the Markdown title.
    let mut in_example = false;
    for line in page.lines().skip(1) {
        if line.starts_with("## ") {
            println!("\n{}", line.trim_start_matches("## ").bold().underline());
        } else if line.starts_with("### ") {
            println!("\n{}", line.trim_start_matches("### ").bold());
        } else if line.starts_with("```") {
            println!("{}", line.dimmed());
            in_example = !in_example;
        } else if in_example {
            if line.contains("<!-- Good -->") {
                println!("{}", "Good:".green());
            } else if line.contains("<!-- Bad -->") {
                println!("{}", "Bad:".red());
            } else {
                println!("  {line}");
            }
        } else if !line.trim().is_empty() {
            println!("{line}");
        } else {
            println!();
        }
    }

    if let Some((_, config_section)) = rule.default_config_section() {
        println!("\n{}", "Default Configuration:".bold());
        println!("{}", format!("[{rule_name}]").dimmed());
        if let Ok(config_str) = toml::to_string_pretty(&config_section) {
            for line in config_str.lines() {
                println!("{}", line.dimmed());
            }
        }
    }
}
