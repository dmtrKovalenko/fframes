//! Discover video controls from the application's clap arguments. Keep renderer options
//! out of the schema and let clap parse the final values with the original validators.
use std::{any::TypeId, collections::BTreeMap, ffi::OsString, ops::RangeInclusive, path::PathBuf};

use clap::{
    Arg, ArgAction, ArgMatches, Args, Command, CommandFactory, FromArgMatches, error::ErrorKind,
};
use serde::Serialize;
use serde_json::Value;

use super::Cli;

type Ranges<'a> = &'a [(&'a str, RangeInclusive<f64>)];

/// Like [`super::parse`], with inclusive limits for numeric controls. Use the long
/// spelling of each application flag. Declare optional scalar options with `#[arg(long)]`.
///
/// ```ignore
/// #[derive(clap::Args)]
/// struct VideoArgs {
///     #[arg(long, global = true, default_value_t = 1.0)]
///     speed: f32,
/// }
/// let args = cli::parse_with_ranges::<VideoArgs>(&[("speed", 0.25..=4.0)]);
/// ```
///
/// `--params` lists the controls and exits before media setup. Add `--json` for
/// the schema and resolved values. A flat JSON object in `--params-json FILE`
/// overrides defaults. Repeated `--set name=value` overrides the file (last wins).
/// Explicit application flags take precedence over both.
pub fn parse_with_ranges<A: Args>(ranges: Ranges<'_>) -> Cli<A> {
    let (cli, params) =
        parse_from::<A>(std::env::args_os().collect(), ranges).unwrap_or_else(|error| error.exit());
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

#[derive(Serialize)]
struct Parameter {
    name: String,
    #[serde(rename = "type")]
    kind: &'static str,
    default: Value,
    value: Value,
    help: String,
    range: Option<[f64; 2]>,
    choices: Vec<String>,
}

fn invalid(message: impl std::fmt::Display) -> clap::Error {
    clap::Error::raw(ErrorKind::ValueValidation, format!("{message}\n"))
}

// Read values after clap's parser, including custom parsers such as "300ms" -> 0.3.
fn scalar(arg: &Arg, matches: &ArgMatches) -> Result<(&'static str, Value), clap::Error> {
    let id = arg.get_id().as_str();
    let ty = arg.get_value_parser().type_id();
    macro_rules! primitive {
        ($kind:literal, $($t:ty),+) => {
            $(if ty == TypeId::of::<$t>() {
                let value = matches.get_one::<$t>(id);
                let json = serde_json::json!(value);
                if value.is_some() && json.is_null() {
                    return Err(invalid(format!("{id} must be finite")));
                }
                return Ok(($kind, json));
            })+
        };
    }
    primitive!("boolean", bool);
    // Use f32's shortest decimal form so a literal like 0.1 stays on its declared bound.
    if ty == TypeId::of::<f32>()
        && let Some(value) = matches.get_one::<f32>(id)
    {
        if !value.is_finite() {
            return Err(invalid(format!("{id} must be finite")));
        }
        let n = value.to_string().parse::<f64>().map_err(invalid)?;
        return Ok(("number", Value::from(n)));
    }
    primitive!("number", f32, f64);
    primitive!(
        "integer", u8, u16, u32, u64, usize, i8, i16, i32, i64, isize
    );
    let raw = matches.get_raw(id).and_then(|mut v| v.next());
    Ok((
        "string",
        serde_json::json!(raw.map(|s| s.to_string_lossy())),
    ))
}

fn default_value(arg: &Arg) -> Result<Value, clap::Error> {
    let Some(value) = arg.get_default_values().first() else {
        return Ok(Value::Null);
    };
    let parser = Arg::new(arg.get_id().clone())
        .long("value")
        .value_parser(arg.get_value_parser().clone())
        .default_value(value.clone());
    let defaults = Command::new("defaults")
        .arg(parser)
        .try_get_matches_from(["defaults"])?;
    Ok(scalar(arg, &defaults)?.1)
}

fn overrides(
    matches: &ArgMatches,
    controls: &BTreeMap<&str, &Arg>,
) -> Result<BTreeMap<String, String>, clap::Error> {
    let mut values = BTreeMap::new();
    if let Some(path) = matches.get_one::<PathBuf>("params-json") {
        let file =
            std::fs::File::open(path).map_err(|e| invalid(format!("{}: {e}", path.display())))?;
        let preset: BTreeMap<String, Value> = serde_json::from_reader(file)
            .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
        for (name, value) in preset {
            let arg = controls
                .get(name.as_str())
                .ok_or_else(|| invalid(format!("unknown parameter {name}")))?;
            let raw = match (scalar(arg, matches)?.0, &value) {
                ("string", Value::String(s)) => s.clone(),
                ("boolean", Value::Bool(_)) | ("number" | "integer", Value::Number(_)) => {
                    value.to_string()
                }
                _ => return Err(invalid(format!("wrong JSON type for {name}"))),
            };
            values.insert(name, raw);
        }
    }
    let levels = std::iter::successors(Some(matches), |m| m.subcommand().map(|(_, sub)| sub));
    for pair in levels.flat_map(|m| m.get_many::<String>("set").into_iter().flatten()) {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| invalid("--set expects name=value"))?;
        if !controls.contains_key(name) {
            return Err(invalid(format!("unknown parameter {name}")));
        }
        values.insert(name.to_owned(), value.to_owned());
    }
    Ok(values)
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
    ranges: Ranges<'_>,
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
    let mut command = parameter_command::<A>();
    let mut probe = command.clone();
    let mut matches = probe.try_get_matches_from_mut(&argv)?;
    let controls: BTreeMap<_, _> = probe
        .get_arguments()
        .filter(|arg| {
            app.get_arguments().any(|a| a.get_id() == arg.get_id())
                && !arg.is_hide_set()
                && !arg.is_hide_default_value_set()
                && !arg.is_required_set()
                && matches!(
                    arg.get_action(),
                    ArgAction::Set | ArgAction::SetTrue | ArgAction::SetFalse
                )
                && arg.get_num_args().is_none_or(|n| n.max_values() <= 1)
                && arg.get_value_delimiter().is_none()
        })
        .filter_map(|arg| Some((arg.get_long()?, arg)))
        .collect();

    let values = overrides(&matches, &controls)?;
    if !values.is_empty() {
        let mut extra = Vec::new();
        for (name, value) in values {
            let arg = controls[name.as_str()];
            if matches.value_source(arg.get_id().as_str())
                == Some(clap::parser::ValueSource::CommandLine)
            {
                continue;
            }
            // Pass an explicit value through clap so conflicts and requirements still apply.
            if matches!(arg.get_action(), ArgAction::SetTrue | ArgAction::SetFalse) {
                command = command.mut_arg(arg.get_id().clone(), |a| {
                    a.action(ArgAction::Set)
                        .num_args(1)
                        .value_parser(clap::value_parser!(bool))
                });
            }
            extra.push(OsString::from(format!("--{name}={value}")));
        }
        let mut argv = argv;
        argv.splice(1..1, extra);
        matches = command.try_get_matches_from(argv)?;
    }

    let mut listing = matches.get_flag("params").then(Vec::new);
    for (name, range) in ranges {
        if !controls.contains_key(name)
            || range.is_empty()
            || !range.start().is_finite()
            || !range.end().is_finite()
        {
            return Err(invalid(format!("invalid numeric range for {name}")));
        }
    }
    for (name, arg) in controls {
        let range = ranges
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, range)| range);
        let (kind, value) = scalar(arg, &matches)?;
        if range.is_some() && !matches!(kind, "number" | "integer") {
            return Err(invalid(format!("{name} needs a numeric type")));
        }
        if let (Some(range), Some(v)) = (range, value.as_f64())
            && !range.contains(&v)
        {
            return Err(invalid(format!("{name} must be in {range:?}")));
        }
        if let Some(params) = &mut listing {
            params.push(Parameter {
                name: name.to_owned(),
                kind,
                value,
                default: default_value(arg)?,
                help: arg.get_help().map_or_else(String::new, ToString::to_string),
                range: range.map(|r| [*r.start(), *r.end()]),
                choices: arg
                    .get_value_parser()
                    .possible_values()
                    .into_iter()
                    .flatten()
                    .filter(|v| !arg.is_hide_possible_values_set() && !v.is_hide_set())
                    .map(|v| v.get_name().to_owned())
                    .collect(),
            });
        }
    }
    Ok((Cli::from_arg_matches_mut(&mut matches)?, listing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Args)]
    struct Controls {
        /// Playback rate.
        #[arg(long, global = true, default_value_t = 1.0)]
        speed: f32,
        #[arg(long, default_value_t = 8)]
        size: usize,
        #[arg(long, default_value = "Draft")]
        title: String,
        #[arg(long)]
        dark: bool,
        #[arg(long, value_parser = ["left", "right"])]
        align: Option<String>,
    }

    fn parse(args: &[&str]) -> Result<(Cli<Controls>, Option<Vec<Parameter>>), clap::Error> {
        let argv = std::iter::once("test")
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        parse_from(argv, &[("speed", 0.5..=4.0)])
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
        assert_eq!(list.len(), 5);
        let get = |name| list.iter().find(|p| p.name == name).unwrap();
        assert_eq!(get("speed").range, Some([0.5, 4.0]));
        assert_eq!(get("speed").default, 1.0);
        assert_eq!(get("speed").value, 3.0);
        assert_eq!(get("dark").default, false);
        assert_eq!(get("dark").value, true);
        assert_eq!(get("align").choices, ["left", "right"]);
        assert_eq!(get("align").value, Value::Null);
        assert_eq!(get("size").value, 8);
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
        let read =
            |argv: &[&str]| parse_from::<Custom>(argv.iter().map(OsString::from).collect(), &[]);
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
        let argv = ["test", "--set", "speed=0.1"].map(OsString::from).to_vec();
        assert!(parse_from::<Controls>(argv, &[("speed", 0.0..=0.1)]).is_ok());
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
