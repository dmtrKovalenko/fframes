//! Typed controls shared by the renderer and the WebAssembly editor.
//! Keep the arguments in the video library so both builds use the same defaults and validators.

use std::{any::TypeId, collections::BTreeMap, ffi::OsString, ops::RangeInclusive};

pub use clap;
use clap::{Arg, ArgAction, ArgMatches, Args, Command, error::ErrorKind};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug)]
enum Widget {
    Slider {
        bounds: RangeInclusive<f64>,
        step: f64,
    },
    Color,
}

impl clap::builder::ArgExt for Widget {}

/// Add editor controls directly to `#[derive(clap::Args)]` fields.
/// Import this trait where you derive the arguments. Plain fields need no annotations.
///
/// ```rust
/// use fframes::params::{clap, ArgExt};
///
/// #[derive(clap::Args)]
/// struct VideoArgs {
///     #[arg(long, default_value_t = 1.0, slider(0.25..=4.0, 0.05))]
///     speed: f32,
///     #[arg(long, default_value = "#ff5500", color())]
///     accent: String,
/// }
/// ```
pub trait ArgExt {
    /// Validate the inclusive limits on every input. The step controls the editor slider.
    fn slider(self, bounds: RangeInclusive<f64>, step: f64) -> Self;
    /// Accept an opaque sRGB color in `#rrggbb` notation.
    fn color(self) -> Self;
}

impl ArgExt for Arg {
    fn slider(self, bounds: RangeInclusive<f64>, step: f64) -> Self {
        self.add(Widget::Slider { bounds, step })
    }

    fn color(self) -> Self {
        self.add(Widget::Color)
    }
}

pub(crate) fn invalid(message: impl std::fmt::Display) -> clap::Error {
    clap::Error::raw(ErrorKind::ValueValidation, format!("{message}\n"))
}

#[derive(Serialize)]
pub(crate) struct Parameter {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub default: Value,
    pub value: Value,
    pub help: String,
    pub range: Option<[f64; 2]>,
    pub step: Option<f64>,
    pub choices: Vec<String>,
    pub control: &'static str,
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

fn describe(
    arg: &Arg,
    name: &str,
    matches: &ArgMatches,
    list: bool,
) -> Result<Option<Parameter>, clap::Error> {
    let (kind, value) = scalar(arg, matches)?;
    let mut range = None;
    let mut step = None;
    let widget = arg.get::<Widget>();
    match widget {
        Some(Widget::Slider {
            bounds,
            step: increment,
        }) => {
            let (min, max) = (*bounds.start(), *bounds.end());
            if !matches!(kind, "number" | "integer")
                || !min.is_finite()
                || !max.is_finite()
                || min >= max
                || !increment.is_finite()
                || *increment <= 0.
                || (kind == "integer" && [min, max, *increment].iter().any(|n| n.fract() != 0.))
            {
                return Err(invalid(format!("invalid slider for {name}")));
            }
            if let Some(n) = value.as_f64()
                && !bounds.contains(&n)
            {
                return Err(invalid(format!("{name} must be in {bounds:?}")));
            }
            range = Some([min, max]);
            step = Some(*increment);
        }
        Some(Widget::Color)
            if kind != "string"
                || value.as_str().is_some_and(|s| {
                    s.len() != 7
                        || !s.starts_with('#')
                        || !s[1..].bytes().all(|b| b.is_ascii_hexdigit())
                }) =>
        {
            return Err(invalid(format!("{name} must be a color in #rrggbb format")));
        }
        _ => {}
    }
    if !list {
        return Ok(None);
    }
    let choices: Vec<_> = arg
        .get_value_parser()
        .possible_values()
        .into_iter()
        .flatten()
        .filter(|v| !arg.is_hide_possible_values_set() && !v.is_hide_set())
        .map(|v| v.get_name().to_owned())
        .collect();
    let control = match widget {
        Some(Widget::Slider { .. }) => "slider",
        Some(Widget::Color) => "color",
        None if kind == "boolean" => "checkbox",
        None if kind == "string" && !choices.is_empty() => "select",
        None if matches!(kind, "number" | "integer") => "number",
        None => "text",
    };
    Ok(Some(Parameter {
        name: name.to_owned(),
        kind,
        value,
        range,
        step,
        control,
        choices,
        default: default_value(arg)?,
        help: arg.get_help().map_or_else(String::new, ToString::to_string),
    }))
}

#[derive(Default)]
pub(crate) struct Inputs {
    pub preset: BTreeMap<String, Value>,
    pub sets: Vec<String>,
    pub list: bool,
}

pub(crate) fn resolve(
    app: &Command,
    mut command: Command,
    mut argv: Vec<OsString>,
    inputs: impl FnOnce(&ArgMatches) -> Result<Inputs, clap::Error>,
) -> Result<(ArgMatches, Option<Vec<Parameter>>), clap::Error> {
    let mut probe = command.clone();
    let mut matches = probe.try_get_matches_from_mut(&argv)?;
    let Inputs { preset, sets, list } = inputs(&matches)?;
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

    let mut values = BTreeMap::new();
    for (name, value) in preset {
        let arg = controls
            .get(name.as_str())
            .ok_or_else(|| invalid(format!("unknown parameter {name}")))?;
        let raw = match (scalar(arg, &matches)?.0, &value) {
            ("string", Value::String(s)) => s.clone(),
            ("boolean", Value::Bool(_)) | ("number" | "integer", Value::Number(_)) => {
                value.to_string()
            }
            _ => return Err(invalid(format!("wrong JSON type for {name}"))),
        };
        values.insert(name, raw);
    }

    for pair in sets {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| invalid("--set expects name=value"))?;
        if !controls.contains_key(name) {
            return Err(invalid(format!("unknown parameter {name}")));
        }
        values.insert(name.to_owned(), value.to_owned());
    }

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
        argv.splice(1..1, extra);
        matches = command.try_get_matches_from(argv)?;
    }

    let mut listing = list.then(Vec::new);
    // Keep declaration order in the editor, and enforce limits even on
    // required or hidden fields that only the command line can set.
    for arg in app.get_arguments() {
        let name = arg.get_long().unwrap_or(arg.get_id().as_str());
        if let Some(control) = controls.get(name) {
            if let Some(parameter) = describe(control, name, &matches, list)?
                && let Some(params) = &mut listing
            {
                params.push(parameter);
            }
        } else if arg.get::<Widget>().is_some() {
            describe(arg, name, &matches, false)?;
        }
    }
    Ok((matches, listing))
}

fn resolve_json<A: Args>(
    json: &str,
    list: bool,
) -> Result<(A, Option<Vec<Parameter>>), clap::Error> {
    let app = A::augment_args(Command::new("video"));
    let preset = serde_json::from_str(json).map_err(invalid)?;
    let (mut matches, params) = resolve(&app, app.clone(), vec!["video".into()], |_| {
        Ok(Inputs {
            preset,
            list,
            ..Default::default()
        })
    })?;
    Ok((A::from_arg_matches_mut(&mut matches)?, params))
}

/// Resolve a flat JSON object of overrides through clap, including conflicts and custom parsers.
/// Pass `"{}"` for the defaults. The video must be constructible without required flags.
pub fn from_json<A: Args>(json: &str) -> Result<A, clap::Error> {
    Ok(resolve_json::<A>(json, false)?.0)
}

/// Return the same control descriptions and defaults as `--params --json`.
pub fn schema_json<A: Args>() -> Result<String, clap::Error> {
    let (_, params) = resolve_json::<A>("{}", true)?;
    Ok(serde_json::json!({ "params": params }).to_string())
}
