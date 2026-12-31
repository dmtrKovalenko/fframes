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

fn parameter_command(command: Command) -> Command {
    add_set(command)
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

// Check the full tree before injecting --set locally and propagating global options.
fn has_reserved_names(command: &Command) -> bool {
    let reserved = ["params", "set", "params-json"];
    command
        .get_groups()
        .any(|g| reserved.contains(&g.get_id().as_str()))
        || command.get_arguments().any(|a| {
            reserved.contains(&a.get_id().as_str())
                || a.get_long().is_some_and(|n| reserved.contains(&n))
                || a.get_all_aliases()
                    .is_some_and(|aliases| aliases.iter().any(|name| reserved.contains(name)))
        })
        || command.get_subcommands().any(has_reserved_names)
}

fn parse_from<A: Args>(
    argv: Vec<OsString>,
) -> Result<(Cli<A>, Option<Vec<Parameter>>), clap::Error> {
    let app = A::augment_args(Command::new("video"));
    let command = Cli::<A>::command();
    let legacy = has_reserved_names(&command);
    // Keep the application's flags and still validate its annotated fields.
    let command = if legacy {
        command
    } else {
        parameter_command(command)
    };
    let (mut matches, listing) = resolve(&app, command, argv, |matches| {
        if legacy {
            return Ok(Inputs::default());
        }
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
            editor: false,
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
    fn long_names_do_not_shadow_short_only_widgets() {
        #[derive(Args)]
        struct Palette {
            #[arg(long = "accent", default_value = "#00ff00")]
            background: String,
            #[arg(short = 'c', color())]
            accent: Option<String>,
        }
        let read = |args: &[&str]| parse_from::<Palette>(args.iter().map(OsString::from).collect());
        assert!(read(&["app", "-c", "red"]).is_err());
        let (cli, params) = read(&["app", "--params", "-c", "#123456"]).unwrap();
        assert_eq!(cli.app.accent.as_deref(), Some("#123456"));
        let params = params.unwrap();
        assert_eq!(params.len(), 1);
        assert_eq!(params[0].value, cli.app.background);
    }

    #[test]
    fn validates_each_repeated_value() {
        #[derive(Args)]
        struct Repeated {
            #[arg(long, slider(0.5..=4.0, 0.05))]
            speed: Vec<f32>,
            #[arg(long, color())]
            accent: Vec<String>,
        }
        let read =
            |args: &[&str]| parse_from::<Repeated>(args.iter().map(OsString::from).collect());
        assert!(read(&["app", "--speed", "1", "--speed", "2"]).is_ok());
        assert!(read(&["app", "--speed", "1", "--speed", "9"]).is_err());
        assert!(read(&["app", "--accent", "#123456", "--accent", "red"]).is_err());
    }

    #[test]
    fn large_integers_stay_exact_at_slider_bounds() {
        #[derive(Args)]
        struct Large {
            #[arg(long, slider(0.0..=9_007_199_254_740_992.0, 1.0))]
            high: Option<u64>,
            #[arg(long, slider(-9_007_199_254_740_992.0..=0.0, 1.0))]
            low: Option<i64>,
        }
        use crate::params::from_json;
        assert!(from_json::<Large>(r#"{"high":9007199254740992,"low":-9007199254740992}"#).is_ok());
        assert!(from_json::<Large>(r#"{"high":9007199254740993}"#).is_err());
        assert!(from_json::<Large>(r#"{"low":-9007199254740993}"#).is_err());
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
    fn overrides_can_supply_a_required_dependency() {
        #[derive(Args)]
        struct Linked {
            #[arg(long, requires = "align")]
            dark: bool,
            #[arg(long)]
            align: Option<String>,
        }
        let read = |args: &[&str]| parse_from::<Linked>(args.iter().map(OsString::from).collect());
        let (cli, _) = read(&["app", "--dark", "--set", "align=left"]).unwrap();
        assert!(cli.app.dark);
        assert_eq!(cli.app.align.as_deref(), Some("left"));
        assert!(read(&["app", "--dark"]).is_err());
        assert!(read(&["app", "--set", "dark=true"]).is_err());
    }

    #[test]
    fn reserved_aliases_keep_the_original_parser() {
        #[derive(Args)]
        struct Legacy {
            #[arg(long, alias = "params", visible_alias = "set")]
            legacy: bool,
        }
        for alias in ["--params", "--set"] {
            let (cli, params) = parse_from::<Legacy>(vec!["app".into(), alias.into()]).unwrap();
            assert!(cli.app.legacy && params.is_none());
        }
    }

    #[test]
    fn application_subcommands_keep_their_own_set_argument() {
        #[derive(clap::Subcommand)]
        enum Action {
            Publish {
                #[arg(long)]
                set: String,
            },
        }
        #[derive(Args)]
        struct Legacy {
            #[command(subcommand)]
            action: Option<Action>,
        }
        let argv = ["app", "publish", "--set", "daily"]
            .map(OsString::from)
            .to_vec();
        let (cli, params) = parse_from::<Legacy>(argv).unwrap();
        assert!(matches!(cli.app.action, Some(Action::Publish { set }) if set == "daily"));
        assert!(params.is_none());
    }

    #[test]
    fn reserved_groups_keep_the_original_parser_and_widget_limits() {
        #[derive(Args)]
        #[group(id = "params")]
        struct Legacy {
            #[arg(long, slider(0.5..=4.0, 0.05))]
            speed: Option<f32>,
        }
        let read = |n: &str| parse_from::<Legacy>(vec!["app".into(), "--speed".into(), n.into()]);
        assert_eq!(read("1.5").unwrap().0.app.speed, Some(1.5));
        assert!(read("10").is_err());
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
        use clap::builder::{PossibleValuesParser, TypedValueParser};

        fn seconds(s: &str) -> Result<f32, &'static str> {
            s.strip_suffix('s')
                .ok_or("missing unit")?
                .parse()
                .map_err(|_| "invalid duration")
        }
        fn time(s: &str) -> Result<f32, &'static str> {
            if s.ends_with('s') {
                return seconds(s);
            }
            s.parse::<f32>()
                .map(|ms| ms / 1000.)
                .map_err(|_| "invalid duration")
        }
        #[derive(Args)]
        struct Custom {
            #[arg(long, default_value = "3s", default_value_if("fast", "true", "2s"), value_parser = seconds, conflicts_with = "hold")]
            duration: f32,
            #[arg(long)]
            hold: bool,
            #[arg(long, hide_default_value = true, default_value = "private")]
            token: String,
            #[arg(long, value_parser = seconds, text())]
            delay: Option<f32>,
            #[arg(long)]
            fast: bool,
            #[arg(long, requires = "duration")]
            fixed: bool,
            #[arg(long, default_value = "4s", default_value_if("fast", "true", "1s"), value_parser = time)]
            ahead: f32,
            #[arg(long, default_value = "1s", default_value_if("fast", "true", "2s"),
                value_parser = PossibleValuesParser::new(["1s", "2s"]).map(|s| if s == "1s" { 1u32 } else { 2 }))]
            interval: u32,
        }
        let read = |argv: &[&str]| parse_from::<Custom>(argv.iter().map(OsString::from).collect());
        let (cli, params) = read(&["app", "--params", "--duration", "2s"]).unwrap();
        assert_eq!(cli.app.duration, 2.);
        let params = params.unwrap();
        assert_eq!(params.len(), 7);
        assert_eq!(params[2].control, "text");
        assert!(params[2].value.is_null());
        assert_eq!(params[0].default, 3.);
        assert_eq!(params[0].value, 2.);
        assert_eq!(params[0].control, "text");
        let read_json = crate::params::from_json::<Custom>;
        assert_eq!(read_json(r#"{"delay":"2s"}"#).unwrap().delay, Some(2.));
        assert_eq!(read_json(r#"{"duration":"2s"}"#).unwrap().duration, 2.);
        assert!(read_json(r#"{"duration":2}"#).is_err());
        assert!(read_json(r#"{"duration":"2s","hold":true}"#).is_err());
        let replay = crate::params::from_json_with_values::<Custom>;
        let (saved, _) = replay(r#"{"duration":3,"hold":true}"#).unwrap();
        assert!(saved.hold);
        assert_eq!(saved.duration, 3.);
        assert!(replay(r#"{"duration":2}"#).is_err());
        assert!(replay(r#"{"duration":"3"}"#).is_err());
        let (_, values) = replay(r#"{"fast":true,"hold":true}"#).unwrap();
        let text: Value = serde_json::from_str(values.text.as_deref().unwrap()).unwrap();
        assert_eq!(text["duration"], "2s");
        assert_eq!(text["ahead"], "1s");
        let (short, _) = replay(&values.values).unwrap();
        assert!(short.fast && short.hold && short.duration == 2. && short.ahead == 1.);
        assert_eq!(short.interval, 2);
        assert!(replay(r#"{"fast":true,"interval":3}"#).is_err());
        let (displayed, _) = replay(r#"{"fast":true,"ahead":1}"#).unwrap();
        assert_eq!(displayed.ahead, 1.);
        let (entered, _) = replay(r#"{"fast":true,"ahead":"1"}"#).unwrap();
        assert_eq!(entered.ahead, 0.001);
        let (fixed, _) = replay(r#"{"fast":true,"duration":2,"fixed":true}"#).unwrap();
        assert!(fixed.fixed && fixed.duration == 2.);
        assert!(replay(r#"{"fast":true,"fixed":true,"hold":false}"#).is_err());
        assert!(replay(r#"{"duration":"2s","hold":true}"#).is_err());
        assert!(read(&["app", "--set", "duration=2s", "--hold"]).is_err());
        assert!(read(&["app", "--set", "duration=1s", "--set", "hold=true"]).is_err());
    }

    #[test]
    fn editor_replays_exact_integers_and_explicit_required_defaults() {
        fn milliseconds(s: &str) -> Result<u64, &'static str> {
            s.strip_suffix("ms")
                .ok_or("missing unit")?
                .parse()
                .map_err(|_| "invalid duration")
        }
        #[derive(Args)]
        struct Settings {
            #[arg(long, default_value = "9007199254740993ms", value_parser = milliseconds, conflicts_with = "hold")]
            time: u64,
            #[arg(long, requires = "time")]
            lock: bool,
            #[arg(long)]
            hold: bool,
            #[arg(long)]
            fast: bool,
            #[arg(long, default_value = "png", default_value_if("fast", "true", "jpg"))]
            format: String,
            #[arg(long, requires = "format")]
            save: bool,
            #[arg(long, conflicts_with = "save")]
            debug: bool,
            #[arg(long, conflicts_with = "debug", requires = "fast")]
            inspect: bool,
        }
        let read = crate::params::from_json_with_values::<Settings>;
        let (_, values) = read(r#"{"fast":true,"format":"jpg","save":true}"#).unwrap();
        let (args, _) = read(&values.values).unwrap();
        assert_eq!(args.time, 9_007_199_254_740_993);
        assert!(args.fast && args.save && !args.debug);
        assert_eq!(args.format, "jpg");
        let (saved, _) = read(r#"{"debug":false,"format":"png","save":true}"#).unwrap();
        assert!(saved.save && !saved.debug && !saved.inspect && saved.format == "png");
        assert!(read(r#"{"inspect":false,"debug":false,"format":"png","save":true}"#).is_ok());
        assert!(read(r#"{"debug":true,"format":"png","save":true}"#).is_err());
        assert!(read(r#"{"fast":true,"save":true}"#).is_err());
        let (_, values) = read(r#"{"lock":true,"hold":true,"format":"png","save":true}"#).unwrap();
        let (args, _) = read(&values.values).unwrap();
        assert!(args.lock && args.hold && args.save);
    }

    #[test]
    fn replay_uses_a_valid_member_of_a_required_group() {
        #[derive(Args)]
        struct Options {
            #[arg(long, group = "format", default_value = "avc", requires = "rate")]
            mp4: String,
            #[arg(long, group = "format", default_value = "vp9")]
            webm: String,
            #[arg(long)]
            rate: Option<u32>,
            #[arg(long, requires = "format")]
            save: bool,
        }
        let read = crate::params::from_json_with_values::<Options>;
        let (_, saved) = read(r#"{"save":true,"webm":"vp9"}"#).unwrap();
        let (replayed, _) = read(&saved.values).unwrap();
        assert!(replayed.save && replayed.rate.is_none());
        assert_eq!(replayed.webm, "vp9");
        assert!(read(r#"{"save":true,"mp4":"avc"}"#).is_err());
    }

    #[test]
    fn unrelated_default_flags_do_not_trigger_each_others_requirements() {
        #[derive(Args)]
        struct Overrides {
            #[arg(long, requires = "count", conflicts_with = "b")]
            a: bool,
            #[arg(long, requires = "count")]
            b: bool,
            #[arg(long, requires = "b")]
            also: bool,
            #[arg(long)]
            count: Option<u32>,
            #[arg(long)]
            mode: Option<String>,
            #[arg(long, default_value_if("mode", "fast", "true"))]
            enabled: bool,
        }
        let read = crate::params::from_json_with_values::<Overrides>;
        let (args, _) = read(r#"{"a":false,"b":false}"#).unwrap();
        assert!(!args.a && !args.b && args.count.is_none());
        let (args, _) = read(r#"{"a":false,"b":false,"mode":"fast","enabled":false}"#).unwrap();
        assert!(!args.enabled);
        assert_eq!(args.mode.as_deref(), Some("fast"));
        assert!(read(r#"{"a":false,"b":true}"#).is_err());
        let implicit = r#"{"also":true,"b":false,"count":1}"#;
        assert!(read(implicit).is_err());
        assert!(crate::params::from_json::<Overrides>(implicit).is_err());
        let (restored, _) = read(r#"{"mode":"fast","also":false,"b":false}"#).unwrap();
        assert!(!restored.also && !restored.b);
        assert_eq!(restored.mode.as_deref(), Some("fast"));
        let schema = crate::params::schema_json::<Overrides>().unwrap();
        let schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
        assert_eq!(schema["params"][3]["control"], "number");
    }

    #[test]
    fn browser_preserves_large_integer_defaults() {
        #[derive(Args)]
        struct Input {
            #[arg(long, default_value_t = 9_007_199_254_740_993_u64)]
            id: u64,
        }
        let read = crate::params::from_json_with_values::<Input>;
        let (_, json) = read("{}").unwrap();
        assert_eq!(json.values, r#"{"id":"9007199254740993"}"#);
        assert_eq!(read(&json.values).unwrap().0.id, 9_007_199_254_740_993);
    }

    #[test]
    fn string_parsers_run_before_widget_validation_and_listing() {
        fn color(s: &str) -> Result<String, &'static str> {
            match s {
                "red" => Ok("#ff0000".to_owned()),
                hex if hex.starts_with('#') => Ok(hex.to_owned()),
                _ => Err("unknown color"),
            }
        }
        #[derive(Args)]
        struct Palette {
            #[arg(long, default_value = "red", value_parser = color, color())]
            accent: String,
        }
        let (_, list) =
            parse_from::<Palette>(["app", "--params"].map(OsString::from).to_vec()).unwrap();
        let accent = &list.unwrap()[0];
        assert_eq!(accent.default, "#ff0000");
        assert_eq!(accent.value, "#ff0000");
        let read = crate::params::from_json::<Palette>;
        assert_eq!(read(r#"{"accent":"red"}"#).unwrap().accent, "#ff0000");
        assert!(read(r##"{"accent":"#xyz"}"##).is_err());
    }

    #[test]
    fn schema_respects_case_insensitive_defaults() {
        #[derive(Args)]
        struct Align {
            #[arg(long, value_parser = ["left", "right"], ignore_case = true, default_value = "LEFT")]
            align: String,
        }
        let (_, list) =
            parse_from::<Align>(["app", "--params"].map(OsString::from).to_vec()).unwrap();
        assert_eq!(list.unwrap()[0].default, "LEFT");
        assert!(crate::params::schema_json::<Align>().is_ok());
    }

    #[test]
    fn default_flags_in_presets_are_implicit() {
        #[derive(Args)]
        struct Timing {
            #[arg(long, conflicts_with_all = ["hold", "sound"])]
            duration: Option<u32>,
            #[arg(long)]
            hold: bool,
            #[arg(long, action = clap::ArgAction::SetFalse)]
            sound: bool,
        }
        let read = crate::params::from_json::<Timing>;
        let timing = read(r#"{"duration":2,"hold":false,"sound":true}"#).unwrap();
        assert_eq!(timing.duration, Some(2));
        assert!(!timing.hold && timing.sound);
        assert!(read(r#"{"duration":2,"hold":true}"#).is_err());
        assert!(read(r#"{"duration":2,"sound":false}"#).is_err());
    }

    #[test]
    fn flag_overrides_use_the_effective_conditional_defaults() {
        #[derive(Args)]
        struct Flags {
            #[arg(long)]
            mode: Option<String>,
            #[arg(long)]
            turbo: bool,
            #[arg(
                long,
                default_value_if("mode", "fast", "true"),
                default_value_if("turbo", "true", "true"),
                conflicts_with = "strict"
            )]
            enabled: bool,
            #[arg(long, action = ArgAction::SetFalse, default_value_if("mode", "fast", "false"))]
            sound: bool,
            #[arg(long)]
            strict: bool,
            #[arg(long, requires = "enabled")]
            inspect: bool,
        }
        let read = crate::params::from_json::<Flags>;
        let (defaults, values) =
            crate::params::from_json_with_values::<Flags>(r#"{"mode":"fast"}"#).unwrap();
        assert!(defaults.enabled && !defaults.sound);
        let values: serde_json::Value = serde_json::from_str(&values.values).unwrap();
        assert_eq!(values["enabled"], true);
        assert_eq!(values["sound"], false);
        let explicit = read(r#"{"mode":"fast","enabled":false,"sound":true}"#).unwrap();
        assert!(!explicit.enabled && explicit.sound);
        let argv = ["app", "--set", "enabled=false", "--set", "mode=fast"]
            .map(OsString::from)
            .to_vec();
        assert!(!parse_from::<Flags>(argv).unwrap().0.app.enabled);
        assert!(read(r#"{"mode":"fast","enabled":true,"strict":true}"#).is_ok());
        assert!(read(r#"{"mode":"fast","enabled":false,"strict":true}"#).is_err());
        assert!(!read(r#"{"turbo":true,"enabled":false}"#).unwrap().enabled);
        assert!(read(r#"{"turbo":true,"enabled":true,"strict":true}"#).is_ok());
        let implicit = r#"{"mode":"fast","enabled":true,"inspect":true}"#;
        assert!(read(implicit).is_err());
        assert!(crate::params::from_json_with_values::<Flags>(implicit).is_err());
        assert!(read(r#"{"enabled":true,"inspect":true}"#).unwrap().inspect);
    }

    #[test]
    fn boolean_overrides_use_the_declared_parser() {
        fn only_true(s: &str) -> Result<bool, &'static str> {
            (s == "true").then_some(true).ok_or("expected true")
        }
        #[derive(Args)]
        struct Flags {
            #[arg(long, value_parser = only_true, default_value_t = true)]
            enabled: bool,
        }
        let read = crate::params::from_json::<Flags>;
        assert!(read(r#"{"enabled":true}"#).unwrap().enabled);
        assert!(read(r#"{"enabled":false}"#).is_err());
        let argv = ["app", "--set", "enabled=false"]
            .map(OsString::from)
            .to_vec();
        assert!(parse_from::<Flags>(argv).is_err());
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
