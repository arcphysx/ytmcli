//! Works out the codes that the addresses of YouTube's best sound need.
//!
//! The recipe is inside YouTube's own web player, a program in JavaScript that
//! changes every few days. The solver finds it there. Both run in a small engine
//! that can do nothing but calculate: no files, no network. That engine is in a
//! process of its own, because it needs a lot of memory for a moment.

use anyhow::{Context as _, Result, anyhow, bail};
use rquickjs::{Context, Function, Object, Runtime};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write, stdin, stdout},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use ytmcli_protocol::system;

/// Makes this program a solver instead of a player.
pub const OPTION: &str = "--solve";

const LIBRARY: &str = include_str!("../solver/yt.solver.lib.min.js");
const SOLVER: &str = include_str!("../solver/yt.solver.core.min.js");
/// The release of the solver. Another one may prepare the player differently.
const EDITION: &str = "0.9.0";
/// What connects the two, and the one function that the engine lacks.
const START: &str = "
    globalThis.structuredClone ??= (value) => JSON.parse(JSON.stringify(value));
    globalThis.require = (name) => (lib.lib ?? lib)[name];
";
const SOLVE: &str = "
    (kind, code, requests) => JSON.stringify((jsc.default ?? jsc)({
        type: kind, [kind === 'player' ? 'player' : 'preprocessed_player']: code,
        requests: JSON.parse(requests), output_preprocessed: kind === 'player',
    }))
";
/// Limits for a player that goes wrong.
const STACK: usize = 16 << 20;
const MEMORY: usize = 1 << 30;
const PATIENCE: Duration = Duration::from_secs(30);

/// YouTube's web player.
pub struct Player {
    /// Tells the servers which recipe is in use.
    pub stamp: u64,
    code: Code,
}

/// Finding the recipe takes seconds. In a prepared player, that is already done.
enum Code {
    New(String),
    Prepared(String),
    /// A prepared one on the [`Shelf`]. It has several megabytes, and only the
    /// solver needs them, for a moment.
    Kept(PathBuf),
}

/// The codes in an address.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Codes {
    /// Without the right one, everything is slow or refused.
    pub n: String,
    pub signature: String,
}

impl Player {
    pub fn new(code: &str) -> Option<Self> {
        Some(Self { stamp: stamp(code)?, code: Code::New(code.into()) })
    }

    /// Whether someone has emptied the shelf.
    pub fn is_lost(&self) -> bool {
        matches!(&self.code, Code::Kept(file) if !file.exists())
    }

    /// Turns the codes that YouTube sent into those that it wants to see. The
    /// first time, this also prepares the player for all other times.
    pub fn solve(&mut self, codes: &Codes) -> Result<Codes> {
        // Not every address has both.
        let wanted = [("n", &codes.n), ("sig", &codes.signature)].into_iter().filter(|(_, code)| !code.is_empty());
        let requests: Value = wanted.map(|(kind, code)| json!({ "type": kind, "challenges": [code] })).collect();
        let kind = if matches!(self.code, Code::New(_)) { "player" } else { "preprocessed" };
        let mut answer: Value = serde_json::from_str(&run_apart(kind, &requests.to_string(), &self.code)?)?;
        let solved = |code: &String| {
            let answers = answer["responses"].as_array().map(Vec::as_slice).unwrap_or_default();
            let solved = answers.iter().find_map(|answer| answer["data"][code].as_str());
            let error = || anyhow!("the solver failed: {}", answer["responses"]);
            if code.is_empty() { Ok(String::new()) } else { solved.map(Into::into).ok_or_else(error) }
        };
        let codes = Codes { n: solved(&codes.n)?, signature: solved(&codes.signature)? };
        if let Value::String(code) = answer["preprocessed_player"].take() {
            self.code = Code::Prepared(code);
        }
        Ok(codes)
    }
}

impl Code {
    fn read(&self) -> Result<String> {
        Ok(match self {
            Self::New(code) | Self::Prepared(code) => code.clone(),
            Self::Kept(file) => fs::read_to_string(file)?,
        })
    }
}

/// Finds the number of a player's recipe.
fn stamp(code: &str) -> Option<u64> {
    let number = |rest: &str| {
        let rest = rest.trim_start().strip_prefix(':')?.trim_start();
        let end = rest.find(|c: char| !c.is_ascii_digit())?;
        (5..=8).contains(&end).then(|| rest[..end].parse().ok()).flatten()
    };
    ["signatureTimestamp", "sts"].iter().find_map(|name| code.split(name).skip(1).find_map(number))
}

/// Runs the solver in a process of its own.
fn run_apart(kind: &str, requests: &str, code: &Code) -> Result<String> {
    // The tests are another program, which can't be started as a solver.
    if cfg!(test) {
        return run(kind.into(), requests.into(), code.read()?);
    }
    let mut command = Command::new(env::current_exe()?);
    command.args([OPTION, kind, requests]).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.stdin(if let Code::Kept(file) = code { File::open(file)?.into() } else { Stdio::piped() });
    let mut solver = command.spawn().context("the solver does not start")?;
    // It reads everything before it answers, so neither waits for the other.
    if let (Some(mut stdin), Code::New(code) | Code::Prepared(code)) = (solver.stdin.take(), code) {
        stdin.write_all(code.as_bytes())?;
    }
    let answer = solver.wait_with_output()?;
    if !answer.status.success() {
        bail!("the solver failed: {}", String::from_utf8_lossy(&answer.stderr).trim());
    }
    Ok(String::from_utf8(answer.stdout)?)
}

/// What the other process does.
pub fn main() -> Result<()> {
    let mut words = env::args().skip(2);
    let (kind, requests) = (words.next().context("no kind")?, words.next().context("no requests")?);
    let mut code = String::new();
    stdin().read_to_string(&mut code)?;
    Ok(stdout().write_all(run(kind, requests, code)?.as_bytes())?)
}

/// Runs the solver, in a thread because it needs a large stack.
fn run(kind: String, requests: String, code: String) -> Result<String> {
    let solve = move || {
        let runtime = Runtime::new()?;
        runtime.set_max_stack_size(STACK);
        runtime.set_memory_limit(MEMORY);
        let started = Instant::now();
        runtime.set_interrupt_handler(Some(Box::new(move || started.elapsed() > PATIENCE)));
        Context::full(&runtime)?.with(|context| {
            let solve = || {
                context.eval::<(), _>(LIBRARY)?;
                context.eval::<(), _>(START)?;
                context.eval::<(), _>(SOLVER)?;
                context.eval::<Function<'_>, _>(SOLVE)?.call((kind, code, requests))
            };
            solve().map_err(|error: rquickjs::Error| {
                let thrown = context.catch();
                let message =
                    thrown.as_object().and_then(|thrown: &Object<'_>| thrown.get::<_, String>("message").ok());
                message.map_or_else(|| anyhow!(error), |message| anyhow!(message))
            })
        })
    };
    let thread = thread::Builder::new().stack_size(STACK + (1 << 20)).spawn(solve)?;
    thread.join().map_err(|_| anyhow!("it crashed"))?
}

/// Keeps a prepared player, for this start and the next ones.
pub struct Shelf(pub PathBuf);

impl Shelf {
    fn path(&self, id: &str) -> Option<PathBuf> {
        let is_name = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte));
        is_name.then(|| self.0.join(format!("player-{id}-{EDITION}.js")))
    }

    pub fn load(&self, id: &str) -> Option<Player> {
        let path = self.path(id)?;
        let mut first = String::new();
        BufReader::new(File::open(&path).ok()?).take(100).read_line(&mut first).ok()?;
        let stamp = first.strip_prefix("// ")?.strip_suffix('\n')?.parse().ok()?;
        Some(Player { stamp, code: Code::Kept(path) })
    }

    /// Moves a prepared player out of the memory. Only the newest one is kept.
    pub fn keep(&self, id: &str, player: &mut Player) {
        let (Some(path), Code::Prepared(code)) = (self.path(id), &player.code) else { return };
        let is_old = |name: &str| name.starts_with("player-") && name.ends_with(".js");
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(is_old) {
                let _ = fs::remove_file(entry.path());
            }
        }
        // To the solver, the first line is a comment.
        let text = format!("// {}\n{code}", player.stamp);
        match system::save(&path, text.as_bytes()) {
            Ok(()) => player.code = Code::Kept(path),
            Err(error) => eprintln!("cannot keep the prepared player: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stamp_is_found() {
        assert_eq!(stamp("a.sts=1;var b={signatureTimestamp:20802,c:1}"), Some(20_802));
        assert_eq!(stamp("stsx;b={sts: 20802001 }"), Some(20_802_001));
        assert_eq!(stamp("sts:12,sts:123456789,"), None);
        assert_eq!(stamp(""), None);
    }

    #[test]
    fn broken_players_are_an_error_and_not_the_end() {
        let mut player = Player::new("var a={sts:12345};").unwrap();
        assert!(player.solve(&Codes { n: "abc".into(), ..Codes::default() }).is_err());
        let mut player = Player::new("sts:12345 is not a program").unwrap();
        assert!(player.solve(&Codes::default()).is_err());
        assert!(Player::new("nothing").is_none());
    }

    #[test]
    fn only_the_newest_player_is_kept() {
        let folder = std::env::temp_dir().join(format!("ytmcli-codes-{}", std::process::id()));
        let shelf = Shelf(folder.clone());
        let keep = |id: &str, code: &str| {
            let mut player = Player { stamp: 5, code: Code::Prepared(code.into()) };
            shelf.keep(id, &mut player);
            player.code
        };
        assert!(matches!(keep("one", "first\nsecond"), Code::Kept(_)));
        let mut one = shelf.load("one").unwrap();
        assert_eq!((one.stamp, one.code.read().unwrap().as_str(), one.is_lost()), (5, "// 5\nfirst\nsecond", false));
        // Nothing has changed in it.
        shelf.keep("one", &mut one);
        keep("two", "x");
        assert!(shelf.load("one").is_none() && one.is_lost() && shelf.load("two").is_some());
        // Without a place on the shelf, it stays in the memory.
        assert!(matches!(keep("../three", "x"), Code::Prepared(_)));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
