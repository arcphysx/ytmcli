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
    env, fs,
    io::{Read, Write, stdin, stdout},
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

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
#[derive(Clone)]
pub struct Player {
    /// Tells the servers which recipe is in use.
    pub stamp: u64,
    code: Arc<str>,
    /// Finding the recipe takes seconds. Here, that is already done.
    is_prepared: bool,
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
        Some(Self { stamp: stamp(code)?, code: code.into(), is_prepared: false })
    }

    pub fn is_prepared(&self) -> bool {
        self.is_prepared
    }

    /// Turns the codes that YouTube sent into those that it wants to see. The
    /// first time, this also prepares the player for all other times.
    pub fn solve(&mut self, codes: &Codes) -> Result<Codes> {
        // Not every address has both.
        let wanted = [("n", &codes.n), ("sig", &codes.signature)].into_iter().filter(|(_, code)| !code.is_empty());
        let requests: Value = wanted.map(|(kind, code)| json!({ "type": kind, "challenges": [code] })).collect();
        let kind = if self.is_prepared { "preprocessed" } else { "player" };
        let mut answer: Value = serde_json::from_str(&run_apart(kind, &requests.to_string(), &self.code)?)?;
        let solved = |code: &String| {
            let answers = answer["responses"].as_array().map(Vec::as_slice).unwrap_or_default();
            let solved = answers.iter().find_map(|answer| answer["data"][code].as_str());
            let error = || anyhow!("the solver failed: {}", answer["responses"]);
            if code.is_empty() { Ok(String::new()) } else { solved.map(Into::into).ok_or_else(error) }
        };
        let codes = Codes { n: solved(&codes.n)?, signature: solved(&codes.signature)? };
        if let Value::String(code) = answer["preprocessed_player"].take() {
            (self.code, self.is_prepared) = (code.into(), true);
        }
        Ok(codes)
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
fn run_apart(kind: &str, requests: &str, code: &str) -> Result<String> {
    // The tests are another program, which can't be started as a solver.
    if cfg!(test) {
        return run(kind.into(), requests.into(), code.into());
    }
    let mut command = Command::new(env::current_exe()?);
    command.args([OPTION, kind, requests]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut solver = command.spawn().context("the solver does not start")?;
    // It reads everything before it answers, so neither waits for the other.
    solver.stdin.take().context("the solver is deaf")?.write_all(code.as_bytes())?;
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

/// Keeps a prepared player for the next start.
pub struct Shelf(pub PathBuf);

impl Shelf {
    fn path(&self, id: &str) -> Option<PathBuf> {
        let is_name = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte));
        is_name.then(|| self.0.join(format!("player-{id}-{EDITION}.js")))
    }

    pub fn load(&self, id: &str) -> Option<Player> {
        let text = fs::read_to_string(self.path(id)?).ok()?;
        let (stamp, code) = text.split_once('\n')?;
        Some(Player { stamp: stamp.strip_prefix("// ")?.parse().ok()?, code: code.into(), is_prepared: true })
    }

    /// Only the newest one is kept.
    pub fn save(&self, id: &str, player: &Player) {
        let Some(path) = self.path(id).filter(|_| player.is_prepared) else { return };
        let is_old = |name: &str| name.starts_with("player-") && name.ends_with(".js");
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(is_old) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let text = format!("// {}\n{}", player.stamp, player.code);
        if let Err(error) = fs::create_dir_all(&self.0).and_then(|()| fs::write(path, text)) {
            eprintln!("cannot keep the prepared player: {error}");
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
        let player = |code: &str| Player { stamp: 5, code: code.into(), is_prepared: true };
        shelf.save("one", &player("first\nsecond"));
        assert_eq!(&*shelf.load("one").unwrap().code, "first\nsecond");
        shelf.save("two", &player("x"));
        assert!(shelf.load("one").is_none() && shelf.load("two").is_some_and(|player| player.stamp == 5));
        shelf.save("../three", &player("x"));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
