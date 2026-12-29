//! Shows how many people open, clone and download ytmcli, as GitHub counts them.
//!
//! GitHub deletes the numbers of a day after two weeks, and only knows the sum of all
//! downloads. So this saves what it sees, outside of the repository. ytmcli itself
//! counts nothing and reports nothing.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs::{self, DirBuilder},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

/// For how many days GitHub keeps the views and clones.
const KEPT: u64 = 14;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Count {
    count: u64,
    uniques: u64,
}

/// What only the archives with a whole browser reached, which version 0.2 had.
const BROWSER: u64 = 20_000_000;

/// The downloads of one version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Downloads {
    app: u64,
    /// The first ones on a computer. Nobody knows that about version 0.1.
    #[serde(alias = "chromium")]
    new: Option<u64>,
}

/// What is saved. Days are written as 2030-01-02.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct History {
    /// When it was last saved, in seconds since 1970.
    saved: u64,
    views: BTreeMap<String, Count>,
    clones: BTreeMap<String, Count>,
    /// The sums that GitHub showed on these days, for every version.
    downloads: BTreeMap<String, BTreeMap<String, Downloads>>,
}

/// What GitHub says now.
struct Now {
    repository: Repository,
    views: Traffic,
    clones: Traffic,
    referrers: Vec<Referrer>,
    releases: Vec<Release>,
}

#[derive(Deserialize)]
struct Repository {
    stargazers_count: u64,
    forks_count: u64,
}

#[derive(Deserialize)]
struct Traffic {
    #[serde(flatten)]
    sum: Count,
    #[serde(rename = "views", alias = "clones")]
    days: Vec<Day>,
}

#[derive(Deserialize)]
struct Day {
    timestamp: String,
    #[serde(flatten)]
    count: Count,
}

#[derive(Deserialize)]
struct Referrer {
    referrer: String,
    #[serde(flatten)]
    count: Count,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    download_count: u64,
}

pub fn show() -> Result<()> {
    let file = file()?;
    let mut history = match fs::read(&file) {
        Ok(saved) => serde_json::from_slice(&saved).with_context(|| format!("{} is damaged", file.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => History::default(),
        Err(error) => return Err(error).with_context(|| format!("cannot read {}", file.display())),
    };
    let now = Now {
        repository: ask("")?,
        views: ask("/traffic/views")?,
        clones: ask("/traffic/clones")?,
        referrers: ask("/traffic/popular/referrers")?,
        // More than the first hundred would need another request.
        releases: ask("/releases?per_page=100")?,
    };
    let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    // GitHub's days begin at midnight UTC.
    let today = String::from_utf8(Command::new("date").args(["-u", "+%Y-%m-%d"]).output()?.stdout)?;
    let missed = history.add(&now, today.trim(), time);
    save(&file, &history)?;

    print!("{}", report(&history, &now, today.trim()));
    if missed > 0 {
        println!("\nThe last time was too long ago: GitHub has deleted about {missed} days in between.");
    }
    println!("\nSaved in {}.", file.display());
    println!("GitHub deletes the days after two weeks, so look again before that.");
    Ok(())
}

/// Next to the key that signs releases, so that `ytm uninstall` keeps it too.
fn file() -> Result<PathBuf> {
    let home = env::var_os("HOME").context("the HOME variable is not set")?;
    Ok(Path::new(&home).join(".config/ytmcli-release/stats.json"))
}

/// Never leaves half a file, because nobody could get the old numbers back.
fn save(file: &Path, history: &History) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(file.parent().context("the file needs a folder")?)?;
    let draft = file.with_extension("json.new");
    fs::write(&draft, serde_json::to_vec_pretty(history)?)?;
    fs::rename(&draft, file).with_context(|| format!("cannot write {}", file.display()))
}

fn ask<T: DeserializeOwned>(what: &str) -> Result<T> {
    let repository = env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://github.com/");
    let answer = Command::new("gh").args(["api", &format!("repos/{repository}{what}")]).output();
    let answer = answer.context(crate::NO_GH)?;
    ensure!(answer.status.success(), "GitHub does not tell: {}", String::from_utf8_lossy(&answer.stderr).trim());
    serde_json::from_slice(&answer.stdout).with_context(|| format!("GitHub's answer about {repository}{what} is new"))
}

impl History {
    /// Adds what GitHub says now. Returns how many days nobody can know any more.
    fn add(&mut self, now: &Now, today: &str, time: u64) -> u64 {
        let days = time.saturating_sub(self.saved) / (24 * 60 * 60);
        let missed = if self.saved == 0 { 0 } else { days.saturating_sub(KEPT) };
        self.saved = time;
        for (known, traffic) in [(&mut self.views, &now.views), (&mut self.clones, &now.clones)] {
            for Day { timestamp, count } in &traffic.days {
                // GitHub also lists the days before there was anything to see.
                if known.is_empty() && *count == Count::default() {
                    continue;
                }
                // Today still grows.
                let day = known.entry(date(timestamp).to_owned()).or_default();
                *day = Count { count: day.count.max(count.count), uniques: day.uniques.max(count.uniques) };
            }
        }
        let downloads = now.releases.iter().filter(|release| !release.draft);
        let downloads = downloads.map(|release| (release.tag_name.clone(), release.downloads()));
        self.downloads.insert(today.to_owned(), downloads.collect());
        missed
    }
}

impl Release {
    fn downloads(&self) -> Downloads {
        let count = |is_wanted: &dyn Fn(&Asset) -> bool| {
            let files = self.assets.iter().filter(|asset| is_wanted(asset));
            files.map(|asset| asset.download_count).reduce(|sum, count| sum + count)
        };
        let is_app = |asset: &Asset| asset.name.starts_with("ytmcli-");
        let is_browser = |asset: &Asset| asset.name.starts_with("chromium-") && asset.size > BROWSER;
        // Updates kept the browser, if there was one. Now, only the installer takes this file.
        let is_first = |asset: &Asset| is_app(asset) && asset.name.ends_with(".tar.gz");
        let has_updates = self.assets.iter().any(|asset| asset.name.ends_with(".tar.xz"));
        let new = count(&is_browser).or_else(|| count(&is_first).filter(|_| has_updates));
        Downloads { app: count(&is_app).unwrap_or_default(), new }
    }
}

fn date(timestamp: &str) -> &str {
    timestamp.split('T').next().unwrap_or_default()
}

fn report(history: &History, now: &Now, today: &str) -> String {
    let mut text = String::new();
    // Writing into a text cannot fail.
    let _ = write_report(&mut text, history, now, today);
    text
}

fn write_report(text: &mut String, history: &History, now: &Now, today: &str) -> std::fmt::Result {
    let Repository { stargazers_count: stars, forks_count: forks } = now.repository;
    writeln!(text, "ytmcli on GitHub: {stars} stars, {forks} forks\n")?;

    writeln!(text, "{:<20}{:>8}{:>10}{:>8}{:>9}", "", "Views", "Visitors", "Clones", "Cloners")?;
    let mut row = |name: &str, views: Count, clones: Count| {
        writeln!(text, "{name:<20}{:>8}{:>10}{:>8}{:>9}", views.count, views.uniques, clones.count, clones.uniques)
    };
    let days: BTreeSet<_> = now.views.days.iter().chain(&now.clones.days).map(|day| date(&day.timestamp)).collect();
    for day in days {
        let (views, clones) = (history.views.get(day), history.clones.get(day));
        if views.or(clones).is_some() {
            row(day, views.copied().unwrap_or_default(), clones.copied().unwrap_or_default())?;
        }
    }
    row(&format!("Last {KEPT} days"), now.views.sum, now.clones.sum)?;
    let all = |days: &BTreeMap<String, Count>| days.values().map(|day| day.count).sum::<u64>();
    let (views, clones) = (all(&history.views), all(&history.clones));
    let first = history.views.keys().chain(history.clones.keys()).min();
    if let Some(first) = first.filter(|_| views > now.views.sum.count || clones > now.clones.sum.count) {
        // Someone who comes on two days is one visitor, but nobody knows who does.
        writeln!(text, "{:<20}{views:>8}{:>10}{clones:>8}{:>9}", format!("Since {first}"), "?", "?")?;
    }

    if !now.referrers.is_empty() {
        writeln!(text, "\n{:<20}{:>8}{:>10}", "They came from", "Views", "Visitors")?;
        for Referrer { referrer, count } in &now.referrers {
            writeln!(text, "{referrer:<20}{:>8}{:>10}", count.count, count.uniques)?;
        }
    }

    writeln!(text, "\n{:<20}{:>8}{:>10}", "Downloads", "All", "Installs")?;
    for release in now.releases.iter().filter(|release| !release.draft) {
        let Downloads { app, new } = release.downloads();
        let new = new.map_or("-".to_owned(), |count| count.to_string());
        writeln!(text, "{:<20}{app:>8}{new:>10}", release.tag_name)?;
    }
    let sum = |versions: &BTreeMap<String, Downloads>| {
        let new: u64 = versions.values().filter_map(|version| version.new).sum();
        (versions.values().map(|version| version.app).sum::<u64>(), new)
    };
    let (app, new) = history.downloads.get(today).map(sum).unwrap_or_default();
    writeln!(text, "{:<20}{app:>8}{new:>10}", "All")?;
    if let Some((day, versions)) = history.downloads.range(..today.to_owned()).next_back() {
        let before = sum(versions);
        let (app, new) = (app.saturating_sub(before.0), new.saturating_sub(before.1));
        writeln!(text, "{:<20}{app:>8}{new:>10}", format!("New since {day}"))?;
    }
    writeln!(text, "\nThe installer and the updates take different files. Before 0.2.0, they did not.")?;
    writeln!(text, "GitHub's own builds, bots and your tests count too.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DAY: u64 = 24 * 60 * 60;

    /// GitHub's answers: views and clones on these days of January, and the downloads.
    fn now(days: &[(u64, u64)], app: u64, new: u64) -> Now {
        let traffic = |name: &str| {
            let list: Vec<_> = days
                .iter()
                .map(|(day, count)| json!({"timestamp": format!("2030-01-{day:02}T00:00:00Z"), "count": count, "uniques": count.min(&3)}))
                .collect();
            let sum: u64 = days.iter().map(|(_, count)| count).sum();
            serde_json::from_value(json!({"count": sum, "uniques": 3, name: list})).unwrap()
        };
        let file = |name: &str, count: u64| json!({"name": name, "download_count": count, "size": 1_000});
        let browser =
            |count: u64| json!({"name": "chromium-linux-x64.tar.xz", "download_count": count, "size": 100_000_000});
        let releases = json!([
            {"tag_name": "v4.0.0", "draft": true, "assets": [file("ytmcli-linux-x64.tar.xz", 9)]},
            {"tag_name": "v3.0.0", "draft": false, "assets": [
                file("chromium-linux-x64.tar.xz", 30), file("ytmcli-linux-x64.tar.gz", 4), file("ytmcli-linux-x64.tar.xz", 40),
            ]},
            {"tag_name": "v2.0.0", "draft": false, "assets": [
                file("SHA256SUMS", 50), file("VERSION", 70), browser(new),
                file("ytmcli-linux-x64.tar.gz", 1), file("ytmcli-linux-x64.tar.xz", app),
            ]},
            {"tag_name": "v1.0.0", "draft": false, "assets": [file("ytmcli-linux-x64.tar.gz", 5)]},
        ]);
        Now {
            repository: serde_json::from_value(json!({"stargazers_count": 7, "forks_count": 2, "id": 1})).unwrap(),
            views: traffic("views"),
            clones: traffic("clones"),
            referrers: serde_json::from_value(json!([{"referrer": "example.com", "count": 4, "uniques": 2}])).unwrap(),
            releases: serde_json::from_value(releases).unwrap(),
        }
    }

    #[test]
    fn days_that_github_deletes_stay_in_the_history() {
        let mut history = History::default();
        assert_eq!(history.add(&now(&[(1, 0), (2, 0), (3, 10), (4, 0), (5, 2)], 1, 0), "2030-01-05", 5 * DAY), 0);
        assert_eq!(history.views.keys().collect::<Vec<_>>(), ["2030-01-03", "2030-01-04", "2030-01-05"]);
        // The 5th was not over yet, and GitHub knows less about the 4th than before.
        assert_eq!(history.add(&now(&[(5, 6), (6, 1)], 1, 0), "2030-01-18", 18 * DAY), 0);
        let views: Vec<_> = history.views.values().map(|day| (day.count, day.uniques)).collect();
        assert_eq!(views, [(10, 3), (0, 0), (6, 3), (1, 1)]);
        assert_eq!(history.views, history.clones);
        // Twenty days later, six of them are gone.
        assert_eq!(history.add(&now(&[], 1, 0), "2030-02-07", 38 * DAY), 6);
        let saved = serde_json::to_vec(&history).unwrap();
        assert_eq!(serde_json::from_slice::<History>(&saved).unwrap(), history);
        // This is how it was saved before 0.3.0.
        let old: Downloads = serde_json::from_value(json!({"app": 5, "chromium": 2})).unwrap();
        assert_eq!(old, Downloads { app: 5, new: Some(2) });
    }

    #[test]
    fn the_report_shows_what_is_new() {
        let row = |report: &str, name: &str| {
            let line = report.lines().find(|line| line.starts_with(name))?;
            Some(line[name.len()..].split_whitespace().collect::<Vec<_>>().join(" "))
        };
        let (mut history, first) = (History::default(), now(&[(1, 0), (2, 8)], 2, 1));
        history.add(&first, "2030-01-02", 2 * DAY);
        let report_1 = report(&history, &first, "2030-01-02");
        assert!(report_1.starts_with("ytmcli on GitHub: 7 stars, 2 forks\n"));
        assert_eq!(row(&report_1, "2030-01-02").as_deref(), Some("8 3 8 3"));
        assert_eq!(row(&report_1, "example.com").as_deref(), Some("4 2"));
        // Neither checksums nor drafts count, and version 1 had one file for everything.
        assert_eq!(row(&report_1, "v3.0.0").as_deref(), Some("44 4"));
        assert_eq!(row(&report_1, "v2.0.0").as_deref(), Some("3 1"));
        assert_eq!(row(&report_1, "v1.0.0").as_deref(), Some("5 -"));
        assert_eq!(row(&report_1, "All").as_deref(), Some("52 5"));
        for missing in ["2030-01-01", "v4.0.0", "Since", "New since"] {
            assert_eq!(row(&report_1, missing), None);
        }

        let second = now(&[(15, 1), (16, 4)], 6, 3);
        history.add(&second, "2030-01-16", 16 * DAY);
        let report_2 = report(&history, &second, "2030-01-16");
        assert_eq!(row(&report_2, "Last 14 days").as_deref(), Some("5 3 5 3"));
        assert_eq!(row(&report_2, "Since 2030-01-02").as_deref(), Some("13 ? 13 ?"));
        assert_eq!(row(&report_2, "All").as_deref(), Some("56 7"));
        assert_eq!(row(&report_2, "New since 2030-01-02").as_deref(), Some("4 2"));
    }

    #[test]
    fn a_saved_history_replaces_the_old_one() {
        let folder = env::temp_dir().join(format!("ytmcli-stats-{}", std::process::id()));
        let file = folder.join("new/stats.json");
        let mut history = History::default();
        for time in [1, 2] {
            history.saved = time;
            save(&file, &history).unwrap();
            assert_eq!(serde_json::from_slice::<History>(&fs::read(&file).unwrap()).unwrap(), history);
        }
        assert_eq!(fs::read_dir(folder.join("new")).unwrap().count(), 1, "no draft is left");
        fs::remove_dir_all(folder).unwrap();
    }
}
