//! The help of the commands, and what is wrong with a command that makes no sense.
//! clap does all the work, but it only speaks English.

use crate::language::say;
use clap::{
    Arg, Command, Error,
    builder::PossibleValue,
    error::{ContextKind, ContextValue, ErrorKind},
};
use std::{error::Error as _, process};

/// What clap returns for a mistake in a command.
const MISTAKE: i32 = 2;

/// Puts our words in the place of clap's own.
pub fn translated(mut command: Command) -> Command {
    // Only then, the options and commands are there that clap adds by itself.
    command.build();
    translate(command)
}

fn translate(command: Command) -> Command {
    let style = *command.get_styles().get_usage();
    let usage = say::usage::usage();
    let command = command
        .help_template(format!(
            "{{before-help}}{{about-with-newline}}\n{style}{usage}{style:#} {{usage}}\n\n{{all-args}}{{after-help}}"
        ))
        .subcommand_help_heading(say::usage::commands())
        .mut_args(|argument| {
            let is_plain = argument.is_positional();
            let argument = match argument.get_id().as_str() {
                "help" => argument.help(say::usage::help()).long_help(say::usage::help()),
                "version" => argument.help(say::usage::version()),
                _ => with_values(argument),
            };
            argument.help_heading(if is_plain { say::usage::arguments() } else { say::usage::options() })
        })
        .mut_subcommands(translate);
    if command.get_name() == "help" { command.about(say::usage::help_command()) } else { command }
}

/// Lists the possible values of an argument, if there are only a few.
fn with_values(argument: Arg) -> Arg {
    let values = argument.get_possible_values();
    if values.is_empty() {
        return argument;
    }
    let names: Vec<_> = values.iter().map(PossibleValue::get_name).collect();
    let help = argument.get_help().map(ToString::to_string).unwrap_or_default();
    argument.help(format!("{help} [{}]", names.join(", "))).hide_possible_values(true)
}

/// Prints what is wrong with the command, or the help that it asks for, and ends the program.
pub fn explain(error: &Error) -> ! {
    let Some(problem) = problem(error) else { error.exit() };
    eprintln!("ytm: {problem}");
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        let usage = usage.to_string();
        eprintln!("\n{} {}", say::usage::usage(), usage.trim_start_matches("Usage:").trim());
    }
    eprintln!("{}", say::errors::more_help("ytm --help"));
    process::exit(MISTAKE)
}

/// `None` for everything that is no mistake or that nobody ever sees.
fn problem(error: &Error) -> Option<String> {
    let list = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(", "),
        _ => String::new(),
    };
    let (name, value) = (list(ContextKind::InvalidArg), list(ContextKind::InvalidValue));
    let problem = match error.kind() {
        ErrorKind::InvalidSubcommand => say::errors::unknown_command(list(ContextKind::InvalidSubcommand)),
        ErrorKind::UnknownArgument => say::errors::unknown_option(name),
        ErrorKind::MissingRequiredArgument => say::errors::missing(name),
        ErrorKind::InvalidValue if value.is_empty() => say::errors::missing(name),
        ErrorKind::InvalidValue => say::errors::wrong_value(value, name),
        ErrorKind::ValueValidation => match error.source() {
            Some(reason) => say::errors::wrong_value_because(value, name, reason),
            None => say::errors::wrong_value(value, name),
        },
        ErrorKind::ArgumentConflict => say::errors::conflict(name, list(ContextKind::PriorArg)),
        _ => return None,
    };
    let similar = [ContextKind::SuggestedSubcommand, ContextKind::SuggestedArg, ContextKind::SuggestedValue]
        .map(|kind| list(kind).replace(", ", "', '"))
        .into_iter()
        .find(|names| !names.is_empty());
    let possible = Some(list(ContextKind::ValidValue)).filter(|values| !values.is_empty());
    let more = possible.map(say::errors::possible).or_else(|| similar.map(say::errors::similar));
    Some([Some(problem), more].into_iter().flatten().collect::<Vec<_>>().join("\n"))
}
