use std::{ffi::OsString, path::PathBuf};

use clap::{Arg, ArgAction, Args, Command, CommandFactory, FromArgMatches};
#[cfg(test)]
use serde_json::Value;

use super::Cli;
use crate::params::{Inputs, Parameter, invalid, resolve};

pub(super) fn parse<A: Args>() -> Cli<A> {
    let (cli, params) =
        parse_from::<A>(std::env::args_os().collect()).unwrap_or_else(|error| error.exit());
    if let Some(params) = params {
        if cli.json {
            println!("{}", serde_json::json!({ "params": params }));
        } else {
            for p in params {
                print!("{} ({}) = {}", p.name, p.kind, p.value);
                if let Some([min, max]) = p.range {
                    print!("  [{min}..={max}]");
                }
                if !p.choices.is_empty() {
                    print!("  [{}]", p.choices.join(", "));
                }
                println!("  {}", p.help);
            }
        }
        std::process::exit(0);
    }
    cli.init_log();
    cli
}

// A global ArgAction::Append loses earlier values across a subcommand boundary.
// Collect the occurrences on each command in order instead.
fn add_set(mut command: Command) -> Command {
    for child in command.get_subcommands_mut() {
        *child = add_set(std::mem::take(child));
    }
    command.arg(
        Arg::new("set")
            .long("set")
            .action(ArgAction::Append)
            .value_name("NAME=VALUE")
            .help("Override a video parameter (repeatable)"),
    )
}

fn parameter_command<A: Args>() -> Command {
    add_set(Cli::<A>::command())
        .arg(
            Arg::new("params")
                .long("params")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("List video parameters and exit. Add --json for types and defaults"),
        )
        .arg(
            Arg::new("params-json")
                .long("params-json")
                .global(true)
                .value_name("FILE")
                .value_parser(clap::value_parser!(PathBuf))
                .help("Read video parameters from a JSON object"),
        )
}

fn parse_from<A: Args>(
    argv: Vec<OsString>,
) -> Result<(Cli<A>, Option<Vec<Parameter>>), clap::Error> {
    let app = A::augment_args(Command::new("video"));
    let reserved = ["params", "set", "params-json"];
    if app.get_arguments().any(|a| {
        reserved.contains(&a.get_id().as_str())
            || a.get_long().is_some_and(|n| reserved.contains(&n))
    }) {
        // Keep older programs which already own these flags working.
        return Ok((<Cli<A> as clap::Parser>::try_parse_from(argv)?, None));
    }

    let (mut matches, listing) = resolve(&app, parameter_command::<A>(), argv, |matches| {
        let preset = if let Some(path) = matches.get_one::<PathBuf>("params-json") {
            let file = std::fs::File::open(path)
                .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
            serde_json::from_reader(file)
                .map_err(|e| invalid(format!("{}: {e}", path.display())))?
        } else {
            std::collections::BTreeMap::new()
        };
        // Collect --set before and after the subcommand, in order.
        let levels = std::iter::successors(Some(matches), |m| m.subcommand().map(|(_, sub)| sub));
        let sets = levels
            .flat_map(|m| m.get_many::<String>("set").into_iter().flatten())
            .cloned()
            .collect();
        Ok(Inputs {
            preset,
            sets,
            list: matches.get_flag("params"),
        })
    })?;
    Ok((Cli::from_arg_matches_mut(&mut matches)?, listing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::ArgExt;

    #[derive(Debug, Args)]
    struct Controls {
        /// Playback rate.
        #[arg(long, global = true, default_value_t = 1.0, slider(0.5..=4.0, 0.05))]
        speed: f32,
        #[arg(long, default_value_t = 8)]
        size: usize,
        #[arg(long, default_value = "Draft")]
        title: String,
        #[arg(long)]
        dark: bool,
        #[arg(long, value_parser = ["left", "right"])]
        align: Option<String>,
        #[arg(long, default_value = "#00ff99", color())]
        accent: String,
    }

    fn parse(args: &[&str]) -> Result<(Cli<Controls>, Option<Vec<Parameter>>), clap::Error> {
        let argv = std::iter::once("test")
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        parse_from(argv)
    }

    #[test]
    fn lists_only_video_controls_and_keeps_types() {
        let (cli, list) = parse(&[
            "--params",
            "--json",
            "--set",
            "speed=3",
            "--set",
            "dark=true",
        ])
        .unwrap();
        assert!(cli.json && cli.app.dark);
        assert_eq!(cli.app.speed, 3.);
        let list = list.unwrap();
        assert_eq!(list.len(), 6);
        let get = |name| list.iter().find(|p| p.name == name).unwrap();
        assert_eq!(get("speed").range, Some([0.5, 4.0]));
        assert_eq!(get("speed").step, Some(0.05));
        assert_eq!(get("speed").control, "slider");
        assert_eq!(get("size").control, "number");
        assert_eq!(get("accent").control, "color");
        assert_eq!(get("title").control, "text");
        assert_eq!(get("dark").control, "checkbox");
        assert_eq!(get("align").control, "select");
        assert_eq!(get("speed").default, 1.0);
        assert_eq!(get("speed").value, 3.0);
        assert_eq!(get("dark").default, false);
        assert_eq!(get("dark").value, true);
        assert_eq!(get("align").choices, ["left", "right"]);
        assert_eq!(get("align").value, Value::Null);
        assert_eq!(get("size").value, 8);
    }

    #[test]
    fn editor_and_cli_share_the_schema_and_validation() {
        let (_, cli) = parse(&["--params"]).unwrap();
        let schema = crate::params::schema_json::<Controls>().unwrap();
        let args = crate::params::from_json::<Controls>(
            r##"{"speed":1.5,"dark":true,"align":"right","accent":"#cd1234"}"##,
        )
        .unwrap();
        assert_eq!(args.speed, 1.5);
        assert!(args.dark);
        assert_eq!(args.accent, "#cd1234");
        assert_eq!(args.align.as_deref(), Some("right"));
        assert_eq!(
            serde_json::from_str::<Value>(&schema).unwrap(),
            serde_json::json!({"params": cli})
        );
        for bad in [
            r#"{"dark":"true"}"#,
            r#"{"speed":4.5}"#,
            r#"{"accent":"pink"}"#,
            r#"{"align":"up"}"#,
            r#"{"renderer":"cpu"}"#,
        ] {
            assert!(crate::params::from_json::<Controls>(bad).is_err(), "{bad}");
        }
        assert!(parse(&["--accent", "orange"]).is_err());
    }

    #[test]
    fn checks_widget_limits_even_on_unlisted_arguments() {
        #[derive(Args)]
        struct Required {
            #[arg(long, slider(1.0..=5.0, 1.0))]
            size: u16,
        }
        let argv = ["test", "--size", "10"].map(OsString::from).to_vec();
        assert!(parse_from::<Required>(argv).is_err());
    }

    #[test]
    fn overrides_apply_before_or_after_commands() {
        let (cli, _) = parse(&[
            "--set",
            "title=x=y",
            "frame",
            "1s",
            "--set",
            "size=42",
            "--set",
            "size=7",
        ])
        .unwrap();
        assert_eq!(cli.app.title, "x=y");
        assert_eq!(cli.app.size, 7);
        assert!(matches!(cli.command, Some(super::super::Command::Frame(_))));
    }

    #[test]
    fn direct_flag_wins_over_set_then_preset_then_default() {
        let path = std::env::temp_dir().join(format!("{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&path, r#"{"title":"Hello","speed":2,"dark":true}"#).unwrap();
        let (cli, _) = parse(&[
            "--params-json",
            path.to_str().unwrap(),
            "--set",
            "speed=3",
            "--speed",
            "1.5",
            "--set",
            "dark=false",
        ])
        .unwrap();
        assert_eq!(cli.app.speed, 1.5);
        assert_eq!(cli.app.title, "Hello");
        assert!(!cli.app.dark);
        std::fs::write(&path, r#"{"dark":"true"}"#).unwrap();
        assert!(parse(&["--params-json", path.to_str().unwrap()]).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn respects_custom_parsers_hidden_values_and_conflicts() {
        fn seconds(s: &str) -> Result<f32, std::num::ParseFloatError> {
            s.trim_end_matches('s').parse()
        }
        #[derive(Args)]
        struct Custom {
            #[arg(long, default_value = "3s", value_parser = seconds, conflicts_with = "hold")]
            duration: f32,
            #[arg(long)]
            hold: bool,
            #[arg(long, hide_default_value = true, default_value = "private")]
            token: String,
        }
        let read = |argv: &[&str]| parse_from::<Custom>(argv.iter().map(OsString::from).collect());
        let (cli, params) = read(&["app", "--params", "--duration", "2s"]).unwrap();
        assert_eq!(cli.app.duration, 2.);
        let params = params.unwrap();
        assert_eq!(params.len(), 2);
        assert_eq!(params[0].default, 3.);
        assert_eq!(params[0].value, 2.);
        assert!(read(&["app", "--set", "duration=2s", "--hold"]).is_err());
        assert!(read(&["app", "--set", "duration=1s", "--set", "hold=true"]).is_err());
    }

    #[test]
    fn float_limits_include_decimal_endpoints() {
        #[derive(Args)]
        struct Decimal {
            #[arg(long, default_value_t = 0.0, slider(0.0..=0.1, 0.01))]
            speed: f32,
        }
        let argv = ["test", "--set", "speed=0.1"].map(OsString::from).to_vec();
        assert!(parse_from::<Decimal>(argv).is_ok());
    }

    #[test]
    fn rejects_bad_values_and_renderer_options() {
        for pair in [
            "speed=NaN",
            "speed=4.1",
            "size=-1",
            "size=2.5",
            "dark=maybe",
            "align=center",
            "scale=2",
            "typo=ok",
            "title",
        ] {
            assert!(parse(&["--set", pair]).is_err(), "{pair}");
        }
        assert!(parse(&["--speed", "0"]).is_err());
    }
}
