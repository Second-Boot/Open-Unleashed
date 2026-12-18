//! **PLATFORM GLUE** (host integration, not the original's behaviour): the console modes that move the player's own game
//! data between devices, run before any window exists like `--export-textures`:
//!
//! * `--send`: an interactive flow for players: finds the game data, looks for a device that shows its receive screen,
//!   asks for the code, sends. Started by the `send_to_device` launcher script of the release archives.
//! * `--send-to <host[:port]> --code <nnnn>`: the same without questions (tests, scripts).
//! * `--receive <dir>`: a desktop receiver that prints its name / code / address and installs into `<dir>`; the
//!   reference of what a phone's receive screen does (`nfs_transfer::recv`).
//! * `--import <folder|zip|iso> <dest>`: extract the game data of a folder, a ZIP or a disc image into `<dest>`.
//!
//! The work is in the `nfs-transfer` crate (`RE/notes/mobile-data-import.md`); this file only talks to the console.

use crate::cli::Cli;
use nfs_transfer::dataset::{self, DirSource, Report};
use nfs_transfer::discovery::{Device, Service, default_discovery, local_ipv4_addrs};
use nfs_transfer::recv::{Event, Receiver, ReceiverConfig};
use nfs_transfer::send::{SendOptions, resolve, send};
use nfs_transfer::{CancelToken, Error, Phase, Progress};
use std::io::{BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};

type R<T> = Result<T, String>;

/// Runs the transfer mode the command line asks for, if any; returns whether one ran. An error is printed and ends the
/// process with status 1 (these modes have no window to show it in).
pub(crate) fn run_if_requested(cli: &Cli) -> bool {
    let wanted = cli.send || cli.send_to.is_some() || cli.receive.is_some() || cli.import.is_some();
    if !wanted {
        return false;
    }
    attach_console();
    let r = if cli.send {
        send_interactive()
    } else if let Some(addr) = cli.send_to.as_deref() {
        send_to(addr, cli.code.as_deref())
    } else if let Some(dir) = cli.receive.as_deref() {
        receive(std::path::Path::new(dir))
    } else {
        import(cli.import.as_deref().unwrap_or(""), cli.import_dest.as_deref())
    };
    if let Err(e) = r {
        eprintln!("\n{e}");
        std::process::exit(1);
    }
    true
}

// ---------------------------------------------------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------------------------------------------------

/// A release build on Windows is a GUI program with no console of its own: take the one of the launcher script.
#[cfg(windows)]
fn attach_console() {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
        fn GetStdHandle(which: u32) -> isize;
        fn SetStdHandle(which: u32, handle: isize) -> i32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *mut c_void, disposition: u32, flags: u32, template: isize) -> isize;
    }
    const PARENT: u32 = u32::MAX;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    unsafe {
        // fails (harmlessly) when the process already has a console, as a debug build has
        AttachConsole(PARENT);
        for (which, name) in [(-10i32 as u32, "CONIN$"), (-11i32 as u32, "CONOUT$"), (-12i32 as u32, "CONOUT$")] {
            let h = GetStdHandle(which);
            if h == 0 || h == -1 {
                let f = CreateFileW(wide(name).as_ptr(), 0xC000_0000, 3, std::ptr::null_mut(), 3, 0, 0);
                if f != -1 {
                    SetStdHandle(which, f);
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn attach_console() {}

fn device_name() -> String {
    for v in ["NFS_DEVICE_NAME", "COMPUTERNAME", "HOSTNAME"] {
        if let Some(n) = std::env::var(v).ok().filter(|n| !n.trim().is_empty()) {
            return n.trim().to_string();
        }
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "OpenUnleashed".into())
}

fn prompt(text: &str) -> R<String> {
    print!("{text}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => Err("No input: this needs a console to type in. Use --send-to <address> --code <code> in scripts.".into()),
        Ok(_) => Ok(line.trim().to_string()),
    }
}

pub(crate) fn fmt_bytes(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 { format!("{:.2} GB", mb / 1024.0) } else if mb >= 10.0 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

pub(crate) fn fmt_eta(secs: f64) -> String {
    let s = secs.round().max(0.0) as u64;
    if s >= 3600 { format!("{} h {} min", s / 3600, s % 3600 / 60) } else if s >= 60 { format!("{} min {} s", s / 60, s % 60) } else { format!("{s} s") }
}

/// One progress line (without the carriage return).
pub(crate) fn progress_line(p: &Progress, verb: &str) -> String {
    let label = match p.phase {
        Phase::Preparing => "Checking files",
        Phase::Copying => verb,
        Phase::Verifying => "Verifying",
        Phase::Installing => "Installing",
    };
    let pct = (p.fraction() * 100.0) as usize;
    let filled = pct * 24 / 100;
    let bar: String = (0..24).map(|i| if i < filled { '#' } else { '-' }).collect();
    let mut s = format!("{label:<14} [{bar}] {pct:>3}%");
    if p.bytes_total > 0 {
        s.push_str(&format!("  {} / {}", fmt_bytes(p.bytes_done), fmt_bytes(p.bytes_total)));
    }
    if p.bytes_per_sec > 1.0 && p.phase == Phase::Copying {
        s.push_str(&format!("  {}/s", fmt_bytes(p.bytes_per_sec as u64)));
        if let Some(eta) = p.eta_secs() {
            s.push_str(&format!("  about {} left", fmt_eta(eta)));
        }
    }
    s
}

/// Prints progress: one rewritten line on a terminal, a line per 10 % otherwise (a script's log).
struct Printer {
    tty: bool,
    verb: &'static str,
    last: Option<(Phase, usize)>,
    drew: bool,
}

impl Printer {
    fn new(verb: &'static str) -> Self {
        Self { tty: std::io::stdout().is_terminal(), verb, last: None, drew: false }
    }
    fn show(&mut self, p: &Progress) {
        let pct = (p.fraction() * 100.0) as usize;
        if self.tty {
            print!("\r{:<100}\r{}", "", progress_line(p, self.verb));
            let _ = std::io::stdout().flush();
            self.drew = true;
        } else if self.last.is_none_or(|(ph, last)| ph != p.phase || pct / 10 != last / 10) {
            println!("{}", progress_line(p, self.verb));
        }
        self.last = Some((p.phase, pct));
    }
    /// Ends the rewritten line.
    fn done(&mut self) {
        if self.drew {
            println!();
            self.drew = false;
        }
    }
}

fn show_report(r: &Report) {
    if let Some(v) = r.variant {
        println!("Edition: {v}");
    } else {
        println!("Edition: not one of the known ones (that is fine: any language version works)");
    }
    for w in &r.warnings {
        println!("Note: {w}");
    }
}

fn err(e: Error) -> String {
    format!("Error: {e}")
}

fn locate_and_check() -> R<(nfs_assets::GamePaths, DirSource, Report)> {
    let paths = nfs_assets::GamePaths::locate().map_err(|e| {
        format!(
            "Error: I cannot find your game data to send.\n\
             Put your GameData and FEData folders into the game/ folder beside this program, or set NFS5_GAME_PATH to the folder that holds them.\n\n{e}"
        )
    })?;
    let src = DirSource::scan_root(&paths.root).map_err(err)?;
    let report = dataset::validate(&src);
    if !report.is_ok() {
        return Err(format!("Error: the game data in {} is not complete:\n  - {}", paths.root.display(), report.errors.join("\n  - ")));
    }
    Ok((paths, src, report))
}

// ---------------------------------------------------------------------------------------------------------------------
// --send
// ---------------------------------------------------------------------------------------------------------------------

fn send_interactive() -> R<()> {
    println!("Send your game data to another device\n");
    let (paths, src, report) = locate_and_check()?;
    println!("Found your game data in {}", paths.root.display());
    println!("{} files, {}", report.files, fmt_bytes(report.bytes));
    show_report(&report);
    println!("\nOn the other device, open the app and choose \"Receive over the network\". Both devices must be on the same network: Wi-Fi, cable or a VPN (over a VPN type the address).");
    let cancel = CancelToken::new();
    let addrs = choose_device(&cancel)?;
    loop {
        let code = loop {
            let c = prompt("Enter the 4-digit code shown on the device: ")?;
            if c.len() == 4 && c.chars().all(|c| c.is_ascii_digit()) {
                break c;
            }
            println!("The code is four digits, like 0427.");
        };
        println!();
        let mut printer = Printer::new("Sending");
        let opts = SendOptions { sender_name: device_name(), ..SendOptions::default() };
        let r = send(&src, &addrs, &code, &opts, &mut |p| printer.show(p), &cancel);
        printer.done();
        match r {
            Ok(rep) => {
                println!("\nDone! {} sent in {}.", fmt_bytes(rep.bytes), fmt_eta(rep.elapsed.as_secs_f64()));
                if rep.already_there > 0 {
                    println!("({} was already on the device from an earlier try.)", fmt_bytes(rep.already_there));
                }
                println!("You can start the game on the device now.");
                return Ok(());
            }
            Err(Error::BadCode { tries_left }) => println!("That code is wrong ({tries_left} tries left). Check the screen of the device.\n"),
            Err(Error::TooManyTries) => println!("Too many wrong codes. The device made a new code: read it from its screen.\n"),
            Err(e) => {
                return Err(format!(
                    "Sending stopped: {e}\nRun this again to continue: what already arrived is kept on the device."
                ));
            }
        }
    }
}

/// Browses for a few seconds, lists what answered, and returns every address of the device the player picked, or the typed one.
fn choose_device(cancel: &CancelToken) -> R<Vec<std::net::SocketAddr>> {
    let disc = default_discovery();
    loop {
        println!("\nLooking for devices on your network...");
        let mut found: Vec<Device> = Vec::new();
        if let Err(e) = disc.browse(Duration::from_secs(6), cancel, &mut |d| {
            if let Some(old) = found.iter_mut().find(|o| o.name == d.name && o.port == d.port) {
                *old = d;
            } else {
                found.push(d);
            }
        }) {
            println!("(The search did not work here: {e}. You can still type the device's address.)");
        }
        if found.is_empty() {
            println!("No device found. Open the receive screen on it and try again, or type its address.");
        } else {
            for (i, d) in found.iter().enumerate() {
                println!("  {}) {}   {}", i + 1, d.name, d.display_addr());
            }
        }
        let answer = prompt("Type a number, or the device's address (like 192.168.1.20 or 192.168.1.20:9460), or press Enter to search again: ")?;
        if answer.is_empty() {
            continue;
        }
        if let Ok(n) = answer.parse::<usize>()
            && n >= 1
            && n <= found.len()
        {
            return Ok(found[n - 1].socket_addrs());
        }
        match resolve(&answer) {
            Ok(a) => return Ok(a),
            Err(e) => println!("{e}"),
        }
    }
}

fn send_to(addr: &str, code: Option<&str>) -> R<()> {
    let code = code.ok_or("Error: --send-to needs --code <the 4 digits shown on the device>")?;
    let (_, src, report) = locate_and_check()?;
    println!("Sending {} files, {} to {addr}", report.files, fmt_bytes(report.bytes));
    let addrs = resolve(addr).map_err(err)?;
    let mut printer = Printer::new("Sending");
    let opts = SendOptions { sender_name: device_name(), ..SendOptions::default() };
    let r = send(&src, &addrs, code, &opts, &mut |p| printer.show(p), &CancelToken::new());
    printer.done();
    let rep = r.map_err(err)?;
    println!("OK sent {} files, {} bytes in {:.1} s ({} already there, {} files sent again)", rep.files, rep.bytes, rep.elapsed.as_secs_f64(), rep.already_there, rep.resent_files);
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------
// --receive
// ---------------------------------------------------------------------------------------------------------------------

fn receive(dest: &std::path::Path) -> R<()> {
    let name = device_name();
    let mut rx = Receiver::bind(ReceiverConfig::new(dest, &name)).map_err(err)?;
    println!("Receive game data into {}", dest.display());
    println!("Device name: {name}");
    println!("Code:        {}", rx.code());
    let addrs = local_ipv4_addrs();
    if addrs.is_empty() {
        println!("Address:     (no network address found) port {}", rx.port());
    }
    for (iface, ip) in &addrs {
        println!("Address:     {ip}:{}   ({iface})", rx.port());
    }
    // announce on the network; the sender can always type the address instead
    let _advert = match default_discovery().advertise(&Service { name: name.clone(), port: rx.port(), proto: nfs_transfer::wire::PROTOCOL_VERSION }) {
        Ok(a) => Some(a),
        Err(e) => {
            println!("(Not announced on the network: {e}. Senders have to type the address.)");
            None
        }
    };
    println!("LISTENING port={} code={}", rx.port(), rx.code());
    println!("Waiting for a sender... (Ctrl-C to stop)");
    let port = rx.port();
    let mut printer = Printer::new("Receiving");
    let cancel = CancelToken::new();
    let r = rx.run(
        &mut |e| match e {
            Event::Listening { .. } => {}
            Event::CodeChanged { code } => {
                printer.done();
                println!("Too many wrong codes. New code: {code}");
                println!("LISTENING port={port} code={code}");
            }
            Event::SenderConnected { peer, name } => println!("Sender connected: {name} ({peer})"),
            Event::WrongCode { tries_left } => println!("A sender typed a wrong code ({tries_left} tries left)"),
            Event::Manifest { files, bytes, already_there } => {
                println!("{files} files, {}{}", fmt_bytes(bytes), if already_there > 0 { format!(", {} already here from an earlier try", fmt_bytes(already_there)) } else { String::new() })
            }
            Event::Progress(p) => printer.show(&p),
            Event::TransferFailed { message, .. } => {
                printer.done();
                println!("The transfer stopped: {message}\nWaiting for a sender to try again...");
            }
        },
        &cancel,
    );
    printer.done();
    let report = r.map_err(err)?;
    println!("Installed into {}: {} files, {}", dest.display(), report.files, fmt_bytes(report.bytes));
    show_report(&report);
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------
// --import
// ---------------------------------------------------------------------------------------------------------------------

fn import(from: &str, dest: Option<&str>) -> R<()> {
    let dest = dest.filter(|d| !d.starts_with("--")).ok_or("Error: --import needs two things: the folder, ZIP or ISO to read, and the folder to install into")?;
    let started = Instant::now();
    println!("Reading {from} ...");
    let src = dataset::open_any(std::path::Path::new(from)).map_err(err)?;
    println!("Found {} files, {} in the {}", src.files().len(), fmt_bytes(src.total_bytes()), src.describe());
    let mut printer = Printer::new("Copying");
    let r = nfs_transfer::install::import(&*src, std::path::Path::new(dest), &mut |p| printer.show(p), &CancelToken::new());
    printer.done();
    let report = r.map_err(err)?;
    println!("Done! Installed into {dest} in {}.", fmt_eta(started.elapsed().as_secs_f64()));
    show_report(&report);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_read_well() {
        assert_eq!(fmt_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(fmt_bytes(510 * 1024 * 1024), "510 MB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024), "3.00 GB");
        assert_eq!(fmt_eta(5.0), "5 s");
        assert_eq!(fmt_eta(130.0), "2 min 10 s");
    }

    #[test]
    fn the_progress_line_has_speed_and_time_left() {
        let p = Progress { phase: Phase::Copying, files_done: 1, files_total: 2, bytes_done: 100 << 20, bytes_total: 200 << 20, current: None, bytes_per_sec: (20 << 20) as f64 };
        let l = progress_line(&p, "Sending");
        assert!(l.contains("50%") && l.contains("20 MB/s") && l.contains("about 5 s left"), "{l}");
    }
}
