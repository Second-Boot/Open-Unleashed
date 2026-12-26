//! **TEST GLUE** (not in the original): `NFS_RES_PROBE=1` logs what the GPU side holds (`Renderer::resource_stats`) and the
//! process's resident memory at each race start, each race end and each change of the front end's 3-D cars, so a long session
//! shows whether anything grows per race or per car (ISS36-VRAM-LEAK). Off, it costs a flag test.

use nfs_renderer::Renderer;

/// The process's resident set in KiB, as `ps` reports it (`None` when it cannot be read).
fn rss_kib() -> Option<u64> {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// When the race load under way began ([`mark`]): the "race start" line's `load_ms` (ISS36-VRAM-REUSE's load times).
static MARK: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// A race load begins (`start_race`).
pub(crate) fn mark() {
    if nfs_game::config::cfg().nfs_res_probe.is_on()
        && let Ok(mut m) = MARK.lock()
    {
        *m = Some(std::time::Instant::now());
    }
}

/// One probe line (`target: "res_probe"`) when `NFS_RES_PROBE` is on: `what` says where it was taken.
pub(crate) fn probe(r: &mut Renderer, what: &str) {
    if !nfs_game::config::cfg().nfs_res_probe.is_on() {
        return;
    }
    let load_ms = if what == "race start" { MARK.lock().ok().and_then(|mut m| m.take()).map_or(0, |t| t.elapsed().as_millis() as u64) } else { 0 };
    let st = r.resource_stats();
    tracing::info!(
        target: "res_probe",
        what,
        textures = st.textures,
        textures_live = st.textures_live,
        texture_mib = st.texture_bytes >> 20,
        meshes = st.meshes,
        meshes_live = st.meshes_live,
        mesh_mib = st.mesh_bytes >> 20,
        arena_mib = st.arena_bytes >> 20,
        arena_chunks = st.arena_chunks,
        materials = st.materials,
        materials_live = st.materials_live,
        captures = r.capture_depth(),
        rss_mib = rss_kib().map_or(0, |k| k >> 10),
        load_ms,
        "RESPROBE"
    );
}
