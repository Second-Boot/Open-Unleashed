//! `asset-extractor hd-export` (ENHANCEMENT E41): the command line of `nfs_assets::hdpack::export` (the textures as PNGs named by
//! their pack keys, plus `manifest.tsv`, for the upscaling pipeline; the game's `--export-textures` writes the same as `--all`).
//!
//! ```text
//! asset-extractor hd-export <outdir> --track alps --car 993      # the pilot set
//! asset-extractor hd-export <outdir> --all                       # every track and every car of the install
//! options: --game <root> (else NFS5_GAME_PATH / the usual places)  --no-png (manifest only)  --only <class,class> (e.g. sky,sky_detail)
//! ```

use anyhow::{bail, Context, Result};
use nfs_assets::hdpack::export::{export, ExportOptions, Note};
use nfs_assets::GamePaths;
use std::path::PathBuf;

pub fn run(args: &[String]) -> Result<()> {
    let mut out: Option<PathBuf> = None;
    let mut opts = ExportOptions { png: true, ..Default::default() };
    let mut game = None::<PathBuf>;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--track" => opts.tracks.push(it.next().context("--track needs a name")?.to_lowercase()),
            "--car" => opts.cars.push(it.next().context("--car needs a model")?.clone()),
            "--all" => opts.all = true,
            "--no-png" => opts.png = false,
            "--only" => opts.only = Some(it.next().context("--only needs a class list")?.split(',').map(|c| c.trim().to_string()).collect()),
            "--game" => game = Some(PathBuf::from(it.next().context("--game needs a path")?)),
            o if o.starts_with("--") => bail!("unknown option {o}"),
            o => out = Some(PathBuf::from(o)),
        }
    }
    let Some(out) = out else { bail!("usage: asset-extractor hd-export <outdir> [--track <name>]... [--car <model>]... [--all] [--game <root>] [--no-png] [--only <class,class>]") };
    let paths = match game {
        Some(root) => GamePaths { root },
        None => GamePaths::locate()?,
    };
    let s = export(&paths, &out, &opts, &mut |note, line| match note {
        Note::Info => println!("{line}"),
        Note::Warning => eprintln!("warning: {line}"),
    })?;
    println!("{} PNGs written to {} ({} manifest rows, {} for HD, {} listed only)", s.pngs, out.display(), s.rows, s.hd_rows, s.rows - s.hd_rows);
    Ok(())
}
