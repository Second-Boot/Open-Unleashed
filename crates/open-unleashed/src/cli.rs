//! The command line, read once at start-up (`main::run`).
//!
//! A small hand parser, not a library: every rule below is the one `run` applied to the raw
//! arguments before this struct existed, kept as it was — a flag's value is the token after the
//! flag's **first** occurrence (whatever that token is), a value that does not parse counts as
//! absent, a flag given without its value is still "present" for the presence tests, and a
//! positional argument is any token that is neither a flag nor the value of a flag that takes one
//! (nor an original-style option: `name=value`, `@file`, `car[0].abs=1`, see [`Cli::options`]).
//!
//! ```text
//! porsche [track] [car] [sim] [--fe[=layout]] [--layout NAME] [--layout-sweep] [--debug-menu]
//!         [--screenshot out.png [--perf-bench N]] [--autotest SECS [--follow]] [--opponents N] [--laps N]
//!         [--quick-knockout] [--backwards] [--mirror] [--record run.csv] [--replay FILE]
//!         [--career ID] [--mission] [--resim PACKAGE [--resim-out REPORT]]
//!         [--net host[:PORT] | --net join:HOST[:PORT] [--net-name NAME]] [--net-browse SECS]
//! open-unleashed --export-textures DIR
//! open-unleashed --send | --send-to HOST[:PORT] --code NNNN | --receive DIR | --import FOLDER|ZIP|ISO DEST
//! open-unleashed --setup | --setup-shot STATE --screenshot out.png
//! ```

/// The flags that take a value: the token after one of them is never a positional argument.
const FLAGS_WITH_VALUE: [&str; 20] = [
    "--export-textures",
    "--setup-shot",
    "--send-to",
    "--code",
    "--receive",
    "--import",
    "--screenshot",
    "--perf-bench",
    "--autotest",
    "--opponents",
    "--record",
    "--laps",
    "--career",
    "--layout",
    "--replay",
    "--net",
    "--net-name",
    "--net-browse",
    "--resim",
    "--resim-out",
];

/// PLATFORM GLUE: the flags that take two values (`--import <source> <destination>`).
const FLAGS_WITH_TWO_VALUES: [&str; 1] = ["--import"];

/// The flags that make a run scripted (no focus taken, see `NO_FOCUS`), by presence alone.
const SCRIPTED_FLAGS: [&str; 5] = ["--autotest", "--screenshot", "--layout-sweep", "--record", "--resim"];

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Cli {
    /// `[track] [car] [sim]`: the tokens that are neither flags nor flag values
    pub positional: Vec<String>,
    /// The original's own command-line options: `name=value`, `car[0].abs=1`, `@file` -- the tokens
    /// 0x4B60D0 scans after `fe.txt` (`nfs_formats::fetxt`); never positional
    pub options: Vec<String>,
    /// `--replay <file>`: play back a recording the port saved
    pub replay: Option<String>,
    /// `--resim <package.json>`: re-simulate an input-exchange race from a server's record (`nfs_game::resim`, `RE/notes/lobby.md` section 15)
    pub resim: Option<String>,
    /// `--resim-out <report.json>`: where the re-simulation writes its report
    pub resim_out: Option<String>,
    /// `--career <id>`: start the next event of tournament `<id>` from the saved career
    pub career: Option<i16>,
    /// `--mission`: start the current Factory Driver mission headlessly
    pub mission: bool,
    /// `--autotest` given (whatever its value)
    pub autotest_flag: bool,
    /// `--autotest <secs>`
    pub autotest: Option<f32>,
    /// `--follow`
    pub follow: bool,
    /// `--opponents <n>`
    pub opponents: Option<u32>,
    /// `--laps <n>`
    pub laps: Option<u32>,
    /// `--quick-knockout`
    pub quick_knockout: bool,
    /// `--record <file.csv>`
    pub record: Option<String>,
    /// `--backwards`
    pub backwards: bool,
    /// `--mirror`
    pub mirror: bool,
    /// `--screenshot <file.png>`
    pub screenshot: Option<String>,
    /// **TEST GLUE** `--perf-bench <frames>` (with `--screenshot`): before the still, the frame is drawn again and timed,
    /// warm-up frames then `<frames>` measured ones, and one `PERF` line is logged (`app/scripted.rs`, `run_perf_bench`)
    pub perf_bench: Option<u32>,
    /// `--layout-sweep`
    pub layout_sweep: bool,
    /// `--fe` / `--fe=<layout>`: the layout named, `QuickRace` when none is (the first token
    /// starting with `--fe`)
    pub fe: Option<String>,
    /// `--debug-menu`
    pub debug_menu: bool,
    /// `--layout` given (whatever its value)
    pub layout_flag: bool,
    /// `--layout <name>`
    pub layout: Option<String>,
    /// `--net` given (whatever its value)
    pub net_flag: bool,
    /// `--net host[:PORT]` / `--net join:HOST[:PORT]`
    pub net: Option<String>,
    /// `--net-name <name>`
    pub net_name: Option<String>,
    /// `--net-browse <secs>`
    pub net_browse: Option<f32>,
    /// one of `--autotest`, `--screenshot`, `--layout-sweep`, `--record` given
    pub scripted: bool,
    /// ENHANCEMENT E41: `--export-textures <dir>`: write every texture of the install under its HD pack name into `<dir>` and quit
    pub export_textures: Option<String>,
    /// PLATFORM GLUE (`transfer_cli.rs`): `--send`, the interactive console flow that sends the game data to a device on the Wi-Fi
    pub send: bool,
    /// PLATFORM GLUE: `--send-to <host[:port]>` (with `--code`): the same without questions
    pub send_to: Option<String>,
    /// PLATFORM GLUE: `--code <nnnn>`: the receiver's one-time code
    pub code: Option<String>,
    /// PLATFORM GLUE: `--receive <dir>`: a desktop receiver that installs into `<dir>`
    pub receive: Option<String>,
    /// PLATFORM GLUE: `--import <folder|zip|iso> <dest>`: extract the game data of a folder / ZIP / disc image into `<dest>`
    pub import: Option<String>,
    pub import_dest: Option<String>,
    /// PLATFORM GLUE (`setup/`): `--setup`, show the first-start setup screen even when the game data is there
    pub setup: bool,
    /// PLATFORM GLUE: `--setup-shot <state>` (with `--screenshot <png>`): draw one state of the setup screen off screen and quit
    pub setup_shot: Option<String>,
}

impl Cli {
    /// **TOOLING:** `--resim` runs with no window, no GPU device, no audio device and no controller layer (the server's plain Linux
    /// box has none of them), unless `NFS_RESIM_GPU=1` asks for the windowed scripted run it used to be (the equivalence check of the two).
    pub(crate) fn headless_resim(&self) -> bool {
        self.resim.is_some() && nfs_game::config::cfg().nfs_resim_gpu.is_off()
    }

    /// The process's own arguments, the program name skipped.
    pub(crate) fn from_env() -> Self {
        // PLATFORM GLUE (Android): no command line on a phone; `NFS_ARGS` (the activity's intent, `openunleashed.env`) is it
        #[cfg(target_os = "android")]
        if let Ok(a) = std::env::var("NFS_ARGS") {
            return Self::parse(&a.split_whitespace().map(String::from).collect::<Vec<_>>());
        }
        Self::parse(&std::env::args().skip(1).collect::<Vec<_>>())
    }

    pub(crate) fn parse(args: &[String]) -> Self {
        let has = |flag: &str| args.iter().any(|a| a == flag);
        let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
        let mut positional = Vec::new();
        let mut options = Vec::new();
        let mut skip = 0u8;
        for a in args {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if a.starts_with("--") {
                skip = if FLAGS_WITH_TWO_VALUES.contains(&a.as_str()) { 2 } else { u8::from(FLAGS_WITH_VALUE.contains(&a.as_str())) };
                continue;
            }
            // 0x4B60D0 reacts to '=', '[' and '@' in a token: those are registry options, not a track or a car
            if a.contains('=') || a.contains('[') || a.starts_with('@') {
                options.push(a.clone());
                continue;
            }
            positional.push(a.clone());
        }
        Self {
            positional,
            options,
            replay: value("--replay").cloned(),
            resim: value("--resim").cloned(),
            resim_out: value("--resim-out").cloned(),
            career: value("--career").and_then(|v| v.parse().ok()),
            mission: has("--mission"),
            autotest_flag: has("--autotest"),
            autotest: value("--autotest").and_then(|v| v.parse().ok()),
            follow: has("--follow"),
            opponents: value("--opponents").and_then(|v| v.parse().ok()),
            laps: value("--laps").and_then(|v| v.parse().ok()),
            quick_knockout: has("--quick-knockout"),
            record: value("--record").cloned(),
            backwards: has("--backwards"),
            mirror: has("--mirror"),
            screenshot: value("--screenshot").cloned(),
            perf_bench: value("--perf-bench").and_then(|v| v.parse().ok()),
            layout_sweep: has("--layout-sweep"),
            fe: args.iter().find(|a| a.starts_with("--fe")).map(|a| match a.split_once('=') {
                Some((_, name)) if !name.is_empty() => name.to_string(),
                _ => "QuickRace".to_string(),
            }),
            debug_menu: has("--debug-menu"),
            layout_flag: has("--layout"),
            layout: value("--layout").cloned(),
            net_flag: has("--net"),
            net: value("--net").cloned(),
            net_name: value("--net-name").cloned(),
            net_browse: value("--net-browse").and_then(|v| v.parse().ok()),
            scripted: SCRIPTED_FLAGS.iter().any(|f| has(f)),
            export_textures: value("--export-textures").cloned(),
            send: has("--send"),
            send_to: value("--send-to").cloned(),
            code: value("--code").cloned(),
            receive: value("--receive").cloned(),
            import: value("--import").cloned(),
            import_dest: args.iter().position(|a| a == "--import").and_then(|i| args.get(i + 2)).cloned(),
            setup: has("--setup"),
            setup_shot: value("--setup-shot").cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(s: &str) -> Cli {
        Cli::parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn a_race_line_reads_its_positionals_and_values() {
        let c = cli("alps 993 --autotest 8 --opponents 3 --record run.csv");
        assert_eq!(c.positional, ["alps", "993"]);
        assert_eq!((c.autotest_flag, c.autotest, c.opponents), (true, Some(8.0), Some(3)));
        assert_eq!(c.record.as_deref(), Some("run.csv"));
        assert!(c.scripted);
        assert!(!c.net_flag && c.net.is_none() && c.fe.is_none());
    }

    #[test]
    fn a_flag_value_is_never_positional_and_a_bare_flag_takes_none() {
        // `--follow` and `--mission` take no value: the token after them is positional
        let c = cli("--follow coastal --laps x --mission 911 --net");
        assert_eq!(c.positional, ["coastal", "911"]);
        assert_eq!(c.laps, None, "a value that does not parse is absent");
        assert!(c.follow && c.mission);
        assert!(c.net_flag && c.net.is_none(), "present without its value");
    }

    #[test]
    fn the_originals_options_are_not_positionals() {
        let c = cli("alps skill=2 993 car[0to1].abs=1 @extra --autotest 8");
        assert_eq!(c.positional, ["alps", "993"]);
        assert_eq!(c.options, ["skill=2", "car[0to1].abs=1", "@extra"]);
    }

    #[test]
    fn the_first_occurrence_wins_and_a_value_may_be_a_flag() {
        let c = cli("--laps 3 --laps 5 --screenshot --record");
        assert_eq!(c.laps, Some(3));
        assert_eq!(c.screenshot.as_deref(), Some("--record"));
        assert!(c.scripted);
    }

    #[test]
    fn the_transfer_modes_read_their_values() {
        let c = cli("--import disc.iso /data/game --code 1234 extra");
        assert_eq!((c.import.as_deref(), c.import_dest.as_deref(), c.code.as_deref()), (Some("disc.iso"), Some("/data/game"), Some("1234")));
        assert_eq!(c.positional, ["extra"], "both values of --import are consumed");
        let c = cli("--send-to 192.168.1.5:9460 --code 0042");
        assert_eq!((c.send_to.as_deref(), c.code.as_deref(), c.send), (Some("192.168.1.5:9460"), Some("0042"), false));
        assert!(cli("--send").send);
        let sh = cli("--setup-shot receive --screenshot a.png --setup");
        assert_eq!((sh.setup, sh.setup_shot.as_deref(), sh.screenshot.as_deref()), (true, Some("receive"), Some("a.png")));
        assert!(sh.positional.is_empty());
        assert_eq!(cli("--receive /tmp/game").receive.as_deref(), Some("/tmp/game"));
        assert!(c.positional.is_empty() && !c.scripted);
    }

    #[test]
    fn fe_names_its_layout_or_the_quick_race() {
        assert_eq!(cli("--fe").fe.as_deref(), Some("QuickRace"));
        assert_eq!(cli("--fe=").fe.as_deref(), Some("QuickRace"));
        assert_eq!(cli("--fe=carcompare --fe=garage").fe.as_deref(), Some("carcompare"));
        let c = cli("--net join:127.0.0.1:9577 --net-name JOINY --net-browse 2.5");
        assert_eq!((c.net.as_deref(), c.net_name.as_deref(), c.net_browse), (Some("join:127.0.0.1:9577"), Some("JOINY"), Some(2.5)));
        assert!(c.positional.is_empty() && !c.scripted);
    }
}
