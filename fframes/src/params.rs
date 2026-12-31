//! Typed controls shared by the renderer and the WebAssembly editor.
//! Keep the arguments in the video library so both builds use the same defaults and validators.

use std::{any::TypeId, collections::BTreeMap, ffi::OsString, ops::RangeInclusive};

pub use clap;
use clap::{
    Arg, ArgAction, ArgMatches, Args, Command,
    error::{ContextKind, ContextValue, ErrorKind},
    parser::ValueSource,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug)]
enum Widget {
    Slider {
        bounds: RangeInclusive<f64>,
        step: f64,
    },
    Color,
    Text,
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
    /// Accept raw text for a numeric or string parser, such as an optional duration written as `2s`.
    fn text(self) -> Self;
}

impl ArgExt for Arg {
    fn slider(self, bounds: RangeInclusive<f64>, step: f64) -> Self {
        self.add(Widget::Slider { bounds, step })
    }

    fn color(self) -> Self {
        self.add(Widget::Color)
    }

    fn text(self) -> Self {
        self.add(Widget::Text)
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
    #[serde(skip)]
    text: Option<String>,
    pub help: String,
    pub range: Option<[f64; 2]>,
    pub step: Option<f64>,
    pub choices: Vec<String>,
    pub control: &'static str,
}

// Read values after clap's parser, including custom parsers such as "300ms" -> 0.3.
fn parsed_values(
    arg: &Arg,
    matches: &ArgMatches,
) -> Result<(&'static str, Vec<Value>), clap::Error> {
    let id = arg.get_id().as_str();
    let ty = arg.get_value_parser().type_id();
    macro_rules! primitive {
        ($kind:literal, $($t:ty),+) => {
            $(if ty == TypeId::of::<$t>() {
                let values: Vec<_> = matches.get_many::<$t>(id).into_iter().flatten()
                    .cloned().map(Value::from).collect();
                if values.iter().any(Value::is_null) {
                    return Err(invalid(format!("{id} must be finite")));
                }
                return Ok(($kind, values));
            })+
        };
    }
    primitive!("boolean", bool);
    // Use f32's shortest decimal form so a literal like 0.1 stays on its declared bound.
    if ty == TypeId::of::<f32>() {
        let mut values = Vec::new();
        for value in matches.get_many::<f32>(id).into_iter().flatten() {
            if !value.is_finite() {
                return Err(invalid(format!("{id} must be finite")));
            }
            values.push(Value::from(
                value.to_string().parse::<f64>().map_err(invalid)?,
            ));
        }
        return Ok(("number", values));
    }
    primitive!("number", f64);
    primitive!(
        "integer", u8, u16, u32, u64, usize, i8, i16, i32, i64, isize
    );
    primitive!("string", String);
    let values = matches
        .get_raw(id)
        .into_iter()
        .flatten()
        .map(|s| Value::from(s.to_string_lossy()))
        .collect();
    Ok(("string", values))
}

fn default_value(arg: &Arg) -> Result<Value, clap::Error> {
    let Some(value) = arg.get_default_values().first() else {
        return Ok(Value::Null);
    };
    let parser = Arg::new(arg.get_id().clone())
        .long("value")
        .ignore_case(arg.is_ignore_case_set())
        .value_parser(arg.get_value_parser().clone())
        .default_value(value.clone());
    let defaults = Command::new("defaults")
        .arg(parser)
        .try_get_matches_from(["defaults"])?;
    Ok(parsed_values(arg, &defaults)?
        .1
        .into_iter()
        .next()
        .unwrap_or_default())
}

fn in_bounds(value: &Value, bounds: &RangeInclusive<f64>) -> bool {
    // The bounds for integer sliders are integral. Widen both signed and
    // unsigned inputs instead of losing low bits in an f64 conversion.
    let integer = value
        .as_i64()
        .map(i128::from)
        .or_else(|| value.as_u64().map(i128::from));
    if let Some(n) = integer {
        (*bounds.start() as i128..=*bounds.end() as i128).contains(&n)
    } else {
        value.as_f64().is_some_and(|n| bounds.contains(&n))
    }
}

fn describe(
    arg: &Arg,
    name: &str,
    matches: &ArgMatches,
    list: bool,
) -> Result<Option<Parameter>, clap::Error> {
    let (kind, values) = parsed_values(arg, matches)?;
    let mut range = None;
    let mut step = None;
    let widget = arg.get::<Widget>();
    match widget {
        Some(Widget::Text) if kind == "boolean" => {
            return Err(invalid(format!(
                "{name} needs a string or numeric parser for text input"
            )));
        }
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
            if !values.iter().all(|v| in_bounds(v, bounds)) {
                return Err(invalid(format!("{name} must be in {bounds:?}")));
            }
            range = Some([min, max]);
            step = Some(*increment);
        }
        Some(Widget::Color)
            if kind != "string"
                || values.iter().filter_map(Value::as_str).any(|s| {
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
    let raw = matches
        .get_raw(arg.get_id().as_str())
        .and_then(|mut raw| raw.next());
    let control = match widget {
        Some(Widget::Slider { .. }) => "slider",
        Some(Widget::Color) => "color",
        None if kind == "boolean" => "checkbox",
        None if kind == "string" && !choices.is_empty() => "select",
        // The parser may produce a number but require a spelling like "2s".
        // A native number input silently discards the suffix.
        None if matches!(kind, "number" | "integer")
            && raw.is_none_or(|s| s.to_string_lossy().parse::<f64>().is_ok()) =>
        {
            "number"
        }
        Some(Widget::Text) | None => "text",
    };
    Ok(Some(Parameter {
        name: name.to_owned(),
        kind,
        value: values.into_iter().next().unwrap_or_default(),
        text: raw
            .filter(|_| control == "text" && matches!(kind, "number" | "integer"))
            .map(|s| s.to_string_lossy().into_owned()),
        range,
        step,
        control,
        choices,
        default: default_value(arg)?,
        help: arg.get_help().map_or_else(String::new, ToString::to_string),
    }))
}

fn editor_decimal(value: &Value) -> Option<String> {
    let number = value.as_number()?;
    (!number.is_f64() && number.as_f64()?.abs() >= 9_007_199_254_740_992.0)
        .then(|| number.to_string())
}

// A parsed default of "3s" can come back as the JSON number 3. A string
// like "3" is raw parser input and must still pass the custom parser.
fn matches_displayed_value(values: &[Value], input: &Value) -> bool {
    values.first().is_some_and(|v| {
        v == input
            || (v.is_f64() && input.is_number() && v.as_f64() == input.as_f64())
            || (input.is_string() && editor_decimal(v).as_deref() == input.as_str())
    })
}

struct Candidate<'a> {
    index: usize,
    arg: &'a Arg,
    raw: String,
    displayed: Option<Value>,
}

impl Candidate<'_> {
    fn is_default(&self, matches: &ArgMatches) -> bool {
        let id = self.arg.get_id().as_str();
        if matches.value_source(id) != Some(ValueSource::DefaultValue) {
            return false;
        }
        if matches.get_raw(id).and_then(|mut raw| raw.next()) == Some(self.raw.as_ref()) {
            return true;
        }
        self.displayed.as_ref().is_some_and(|input| {
            parsed_values(self.arg, matches)
                .is_ok_and(|(_, values)| matches_displayed_value(&values, input))
        })
    }
}

// Clap reports the argument's usage or a group of alternatives in this context.
// Restoring an unrelated conflicting flag can silently waive a requirement.
fn required_input(name: &str, arg: &Arg) -> bool {
    let usage = arg.to_string();
    name == usage
        || name
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .is_some_and(|group| group.split('|').any(|member| member == usage))
}

// A saved default should not activate clap conflicts. An explicit input can
// still require another field even when its value is the default.
fn apply_overrides(
    command: Command,
    mut argv: Vec<OsString>,
    candidates: &[Candidate<'_>],
    initial: &ArgMatches,
) -> Result<ArgMatches, clap::Error> {
    let parse = |argv: &[OsString], omit: &[bool], partial| {
        command.clone().ignore_errors(partial).try_get_matches_from(
            argv.iter()
                .zip(omit)
                .filter_map(|(arg, skip)| (!skip).then_some(arg)),
        )
    };
    // Drop matching defaults together. Supplying even one of a pair of
    // conflicting flags can introduce requirements of its own.
    let mut omit = vec![false; argv.len()];
    for candidate in candidates {
        omit[candidate.index] = candidate.is_default(initial);
    }

    let mut deferred = Vec::new();
    let mut checked_conditional = false;
    let mut alternatives = Vec::new();
    'resolve: loop {
        let result = parse(&argv, &omit, false);
        let defaults = match &result {
            Ok(matches) => matches,
            // The displayed number 2 can mean the conditional default "2s".
            // Defer each rejected spelling once, so clap sees the other inputs
            // before we compare it to the parsed default below.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ValueValidation | ErrorKind::InvalidValue
                ) =>
            {
                let Some(ContextValue::String(name)) = error.get(ContextKind::InvalidArg) else {
                    return result;
                };
                let Some(input) = candidates.iter().find(|c| {
                    c.displayed.is_some()
                        && !deferred.contains(&c.index)
                        && c.arg.to_string() == *name
                }) else {
                    return result;
                };
                deferred.push(input.index);
                omit[input.index] = true;
                continue;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ArgumentConflict | ErrorKind::MissingRequiredArgument
                ) =>
            {
                &parse(&argv, &omit, true)?
            }
            Err(_) => return result,
        };
        // Omitted inputs must keep their values even after a conditional
        // default changes. Only return matches from a full validation.
        for input in candidates {
            if omit[input.index] && !input.is_default(defaults) {
                omit[input.index] = false;
                continue 'resolve;
            }
        }
        if !checked_conditional {
            // A displayed conditional default can parse as a different value
            // (e.g. a parser reads a bare "2" as milliseconds and "2s" as seconds).
            // A redundant flag must also remain implicit for requirements.
            checked_conditional = true;
            let mut changed = false;
            for input in candidates {
                if !omit[input.index] {
                    omit[input.index] = true;
                    let trial = parse(&argv, &omit, true)?;
                    if candidates
                        .iter()
                        .any(|c| omit[c.index] && !c.is_default(&trial))
                    {
                        omit[input.index] = false;
                    } else {
                        changed = true;
                    }
                }
            }
            if changed {
                continue;
            }
        }

        if let Err(error) = &result
            && error.kind() == ErrorKind::MissingRequiredArgument
            && let Some(ContextValue::Strings(names)) = error.get(ContextKind::InvalidArg)
        {
            // Restore one requirement at a time. Members of an argument group
            // can have different conflicts and requirements of their own.
            for required in names {
                let previous = alternatives.len();
                for input in candidates.iter().rev() {
                    let arg = input.arg;
                    if omit[input.index]
                        && matches!(arg.get_action(), ArgAction::Set)
                        && let Some(name) = arg.get_long()
                        && required_input(required, arg)
                        && let Some(value) = defaults
                            .get_raw(arg.get_id().as_str())
                            .and_then(|mut raw| raw.next())
                    {
                        // Use the parser's own spelling for a required default.
                        let mut args = argv.clone();
                        args[input.index] = format!("--{name}={}", value.to_string_lossy()).into();
                        let mut mask = omit.clone();
                        mask[input.index] = false;
                        // Clap's usage list also names requirements waived by a
                        // conflict. Restoring one would hide the actual omission.
                        if let Err(error) = parse(&args, &mask, false)
                            && error.kind() == ErrorKind::ArgumentConflict
                        {
                            continue;
                        }
                        alternatives.push((args, mask));
                    }
                }
                if alternatives.len() != previous {
                    break;
                }
            }
        }
        if result.is_err()
            && let Some(next) = alternatives.pop()
        {
            (argv, omit) = next;
            continue;
        }
        return result;
    }
}

#[derive(Default)]
pub(crate) struct Inputs {
    pub preset: BTreeMap<String, Value>,
    pub sets: Vec<String>,
    pub list: bool,
    pub editor: bool,
}

pub(crate) fn resolve(
    app: &Command,
    mut command: Command,
    mut argv: Vec<OsString>,
    inputs: impl FnOnce(&ArgMatches) -> Result<Inputs, clap::Error>,
) -> Result<(ArgMatches, Option<Vec<Parameter>>), clap::Error> {
    let mut probe = command.clone();
    // An explicit flag may require a value supplied by --set or a preset.
    // Read partial matches only for this error and always validate them below.
    let (mut matches, needs_validation) = match probe.try_get_matches_from_mut(&argv) {
        Ok(matches) => (matches, false),
        Err(error) if error.kind() == ErrorKind::MissingRequiredArgument => (
            command
                .clone()
                .ignore_errors(true)
                .try_get_matches_from(&argv)?,
            true,
        ),
        Err(error) => return Err(error),
    };
    let Inputs {
        preset,
        sets,
        list,
        editor,
    } = inputs(&matches)?;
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
        let (kind, initial) = parsed_values(arg, &matches)?;
        let mut raw = match (kind, &value) {
            ("string" | "number" | "integer", Value::String(s)) => s.clone(),
            ("boolean", Value::Bool(b)) => b.to_string(),
            ("number" | "integer", Value::Number(n)) => n.to_string(),
            _ => return Err(invalid(format!("wrong JSON type for {name}"))),
        };
        // Restore the parser's original spelling before resolving dependent arguments.
        let id = arg.get_id().as_str();
        if editor
            && matches.value_source(id) == Some(ValueSource::DefaultValue)
            && matches_displayed_value(&initial, &value)
            && let Some(default) = matches.get_raw(id).and_then(|mut values| values.next())
        {
            raw = default.to_string_lossy().into_owned();
        }
        values.insert(name, (raw, editor.then_some(value)));
    }

    for pair in sets {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| invalid("--set expects name=value"))?;
        if !controls.contains_key(name) {
            return Err(invalid(format!("unknown parameter {name}")));
        }
        values.insert(name.to_owned(), (value.to_owned(), None));
    }

    if needs_validation || !values.is_empty() {
        let mut extra = Vec::new();
        let mut candidates = Vec::new();
        for (name, (value, displayed)) in values {
            let arg = controls[name.as_str()];
            let id = arg.get_id().as_str();
            if matches.value_source(id) == Some(ValueSource::CommandLine) {
                continue;
            }
            extra.push(OsString::from(format!("--{name}={value}")));
            let flag = matches!(arg.get_action(), ArgAction::SetTrue | ArgAction::SetFalse);
            if flag || displayed.is_some() {
                candidates.push(Candidate {
                    index: extra.len(),
                    arg,
                    raw: value,
                    displayed,
                });
            }
            if flag {
                command = command.mut_arg(arg.get_id().clone(), |a| {
                    a.action(ArgAction::Set)
                        .num_args(1)
                        .default_values(arg.get_default_values().iter().cloned())
                        .value_parser(arg.get_value_parser().clone())
                });
            }
        }
        argv.splice(1..1, extra);
        matches = apply_overrides(command, argv, &candidates, &matches)?;
    }

    let mut listing = list.then(Vec::new);
    // Keep declaration order in the editor, and enforce limits even on
    // required or hidden fields that only the command line can set.
    for arg in app.get_arguments() {
        let name = arg.get_long().unwrap_or(arg.get_id().as_str());
        if let Some(control) = controls.get(name).filter(|c| c.get_id() == arg.get_id()) {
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
    let (mut matches, mut params) = resolve(&app, app.clone(), vec!["video".into()], |_| {
        Ok(Inputs {
            preset,
            list,
            editor: list,
            ..Default::default()
        })
    })?;
    // JavaScript cannot represent every i64/u64 as a number. Send exact
    // decimal strings for those values, as accepted by numeric parameters.
    for param in params.iter_mut().flatten().filter(|p| p.kind == "integer") {
        for value in [&mut param.default, &mut param.value] {
            if let Some(decimal) = editor_decimal(value) {
                *value = Value::String(decimal);
            }
        }
    }
    Ok((A::from_arg_matches_mut(&mut matches)?, params))
}

/// Resolve a flat JSON object of overrides through clap, including conflicts and custom parsers.
/// Pass `"{}"` for the defaults. The video must be constructible without required flags.
///
/// Numeric arguments also accept a string for parsers that require units, such as
/// `"300ms"`. Boolean arguments require JSON booleans.
///
/// JSON and `--set` leave a flag implicit when they repeat its effective default
/// (`false` for `SetTrue`, `true` for `SetFalse`, unless configured otherwise).
/// Conditional defaults take other supplied values into account.
/// Changing the value activates the flag's conflicts and requirements.
pub fn from_json<A: Args>(json: &str) -> Result<A, clap::Error> {
    Ok(resolve_json::<A>(json, false)?.0)
}

/// JSON for the editor bridge. Numeric frame values and text entered into
/// custom parsers have different representations, for example 4 and "4s".
#[doc(hidden)]
pub struct EditorValues {
    pub values: String,
    pub text: Option<String>,
}

/// Resolve editor inputs and return their effective values for the controls.
/// Replaying a displayed default leaves it implicit for clap conflict checks.
/// The JSON object includes conditional defaults and omits absent optional fields.
#[doc(hidden)]
pub fn from_json_with_values<A: Args>(json: &str) -> Result<(A, EditorValues), clap::Error> {
    let (args, params) = resolve_json::<A>(json, true)?;
    let mut values = serde_json::Map::new();
    let mut text = serde_json::Map::new();
    for param in params.into_iter().flatten().filter(|p| !p.value.is_null()) {
        if let Some(input) = param.text {
            text.insert(param.name.clone(), Value::String(input));
        }
        values.insert(param.name, param.value);
    }
    Ok((
        args,
        EditorValues {
            values: Value::Object(values).to_string(),
            text: (!text.is_empty()).then(|| Value::Object(text).to_string()),
        },
    ))
}

/// Return the controls and defaults for the browser. Integers outside the
/// safe JavaScript range use decimal strings to preserve every digit.
pub fn schema_json<A: Args>() -> Result<String, clap::Error> {
    let (_, params) = resolve_json::<A>("{}", true)?;
    Ok(serde_json::json!({ "params": params }).to_string())
}
