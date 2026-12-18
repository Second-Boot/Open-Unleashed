//! PLATFORM GLUE (Android; the private phone build, `packaging/android/README.md`). Not the original's.
//!
//! The model is SDL's own (SDL's `docs/README-android.md`): `UnleashedActivity` (`packaging/android/java/`) is an `SDLActivity`, whose
//! Java classes come from the SDL source the native library is built from; it loads `libSDL3.so` and this crate root built as
//! `libopen_unleashed_android.so` (the example `open_unleashed_android`, feature `android`), and runs [`SDL_main`] on its own thread
//! (`SDLThread`). The window, the fingers, the keys, the on-screen keyboard, the pads, the lifecycle and the screen kept on are SDL's
//! from there, as on the desktops (`nfs-window`, `nfs-input`).
//!
//! * **Thread.** `SDLThread` is a Java thread with Java's small stack: [`SDL_main`] runs [`crate::main`] on a thread of its own with
//!   the desktop main thread's room and more (64 MB), and waits for it. SDL's video thread is the one that starts SDL's video, so
//!   that thread is SDL's main thread from then on.
//! * **Folders.** The game data is not in the APK: the first-start setup screen (`setup/`) installs it into `<external files>/game`, or `push_data.sh` copies it to `<external files>/game` (`/sdcard/Android/data/
//!   <package>/files/game`, `NFS5_GAME_PATH`); the HD pack, when pushed, is `<external files>/hd_textures` (`NFS_HD_TEX_DIR`). The
//!   saves stay in the app's private folder (`HOME` = the internal files dir, so the Linux data dir `~/.local/share/
//!   PorscheUnleashed` is there, the shader cache `shader-cache/` in it). The working directory is the external files dir: a relative
//!   `--screenshot` / `--record` path lands where `adb pull` reaches it; the photos go to `<external files>/photos`.
//! * **Switches.** A phone app has no command line and no environment: `<external files>/openunleashed.env` holds `KEY=value` lines,
//!   and the activity's intent extras (`--es args "..."`, `--es enh ...`, `--es env "K=V K=V"`) set the variables before this
//!   starts (they win over the file). `NFS_ARGS` is the command line (`cli.rs`).
//! * **Log.** stdout / stderr (the game's tracing log) are copied to `<external files>/open-unleashed.log` (the previous run's is
//!   `.prev.log`) and to logcat (tag `OpenUnleashed`), a panic's backtrace and a fatal signal included.
//! * **Sound.** cpal's AAudio output reads the activity through `ndk-context` (its JNI calls), which is set here from SDL's.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: i32, tag: *const c_char, text: *const c_char) -> i32;
}

/// One line to the log file (it stops growing at 64 MB) and to logcat.
fn raw_log(line: &str) {
    static BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let written = BYTES.fetch_add(line.len() + 1, std::sync::atomic::Ordering::Relaxed);
    if written < 64 << 20
        && let Ok(mut g) = LOG.lock()
        && let Some(f) = g.as_mut()
    {
        let _ = f.write_all(line.as_bytes());
        let _ = f.write_all(b"\n");
        let _ = f.flush();
    }
    let tag = c"OpenUnleashed";
    // logcat cuts a line at about 4000 bytes: a backtrace goes line by line
    for l in line.split('\n') {
        if let Ok(c) = CString::new(l.replace('\0', " ")) {
            // SAFETY: two NUL-terminated strings; priority 4 = ANDROID_LOG_INFO
            unsafe { __android_log_write(4, tag.as_ptr(), c.as_ptr()) };
        }
    }
}

/// stdout and stderr into a pipe whose reader copies every line to the log file and to logcat.
fn start_log(dir: &Path) {
    let path = dir.join("open-unleashed.log");
    let _ = std::fs::rename(&path, dir.join("open-unleashed.prev.log"));
    if let Ok(file) = std::fs::File::create(&path) {
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    }
    // SAFETY: plain POSIX calls on descriptors this function owns; 1 and 2 are replaced by the pipe's writing end
    unsafe {
        let mut fds = [0i32; 2];
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        libc::dup2(fds[1], 1);
        libc::dup2(fds[1], 2);
        libc::close(fds[1]);
        let rd = fds[0];
        let _ = std::thread::Builder::new().name("log-tee".into()).spawn(move || {
            use std::io::Read;
            use std::os::unix::io::FromRawFd;
            let mut f = std::fs::File::from_raw_fd(rd);
            let mut buf = [0u8; 4096];
            let mut pending: Vec<u8> = Vec::new();
            loop {
                match f.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pending.extend_from_slice(&buf[..n]);
                        while let Some(i) = pending.iter().position(|b| *b == b'\n') {
                            let line: Vec<u8> = pending.drain(..=i).collect();
                            raw_log(String::from_utf8_lossy(&line[..line.len() - 1]).as_ref());
                        }
                        if pending.len() > 1 << 16 {
                            raw_log(String::from_utf8_lossy(&pending).as_ref());
                            pending.clear();
                        }
                    }
                }
            }
        });
    }
}

/// A fatal signal's backtrace into the log (the panic hook is `diag.rs`'s, whose `eprintln!` reaches the tee).
fn install_signal_log() {
    const SIGNALS: [i32; 5] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT];
    /// Android's own handlers (they write the tombstone), put back before the signal is raised again
    static OLD: std::sync::OnceLock<[libc::sigaction; 5]> = std::sync::OnceLock::new();
    extern "C" fn on_signal(sig: i32) {
        // the backtrace allocates and locks: after a crash inside the allocator it may wait for ever, and the alarm ends that
        // SAFETY: async-signal-safe; SIGALRM's default action ends the process
        unsafe { libc::alarm(5) };
        let bt = std::backtrace::Backtrace::force_capture();
        raw_log(&format!("FATAL SIGNAL {sig}\n{bt}"));
        // SAFETY: the former action of the same signal, raised again
        unsafe {
            libc::alarm(0);
            match SIGNALS.iter().position(|s| *s == sig).and_then(|i| OLD.get().map(|o| &o[i])) {
                Some(old) => {
                    libc::sigaction(sig, old, std::ptr::null_mut());
                }
                None => {
                    libc::signal(sig, libc::SIG_DFL);
                }
            }
            libc::raise(sig);
        }
    }
    // SAFETY: installs a handler for the fatal signals only
    unsafe {
        let mut old: [libc::sigaction; 5] = std::mem::zeroed();
        for (s, o) in SIGNALS.iter().zip(&mut old) {
            libc::sigaction(*s, std::ptr::null(), o);
        }
        let _ = OLD.set(old);
        for s in SIGNALS {
            libc::signal(s, on_signal as *const () as usize);
        }
    }
}

fn set_default(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    if std::env::var_os(key).is_none_or(|v| v.is_empty()) {
        // SAFETY: start-up, before the game starts any thread that reads the environment (the log tee reads none)
        unsafe { std::env::set_var(key, value) };
    }
}

/// `openunleashed.env`: `KEY=value` lines, `#` comments; a variable the intent already set is kept.
fn read_env_file(dir: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join("openunleashed.env")) else { return };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match line.split_once('=') {
            Some((k, v)) if !k.trim().is_empty() => {
                let (k, v) = (k.trim(), v.trim());
                if std::env::var_os(k).is_some() {
                    println!("android: openunleashed.env: {k} kept from the intent");
                } else {
                    println!("android: openunleashed.env: {k}={v}");
                    set_default(k, v);
                }
            }
            _ => println!("android: openunleashed.env: line ignored: {line}"),
        }
    }
}

fn sdl_path(p: *const c_char) -> Option<PathBuf> {
    // SAFETY: SDL's own string (or NULL), valid while SDL runs
    (!p.is_null()).then(|| PathBuf::from(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()))
}

/// A function of the JNI environment's table, by its index in the JNI specification's `JNINativeInterface`.
///
/// SAFETY: `env` is a live `JNIEnv*` of this thread and `T` the function type of that slot.
unsafe fn jni_fn<T: Copy>(env: *mut c_void, index: usize) -> T {
    // SAFETY: a `JNIEnv*` points at the pointer to the function table (an array of function pointers)
    unsafe {
        let table = *(env as *const *const *const c_void);
        std::mem::transmute_copy(&*table.add(index))
    }
}

/// `ndk-context` from SDL's JNI: the Java VM and a global reference to the activity (cpal's AAudio host asks Java's
/// `AudioManager` through them; the reference lives as long as the process).
fn init_ndk_context() {
    /// `NewGlobalRef` / `GetJavaVM` (the JNI specification's table)
    const NEW_GLOBAL_REF: usize = 21;
    const DELETE_LOCAL_REF: usize = 23;
    const GET_JAVA_VM: usize = 219;
    // SAFETY: SDL's JNI environment of this thread (it attaches the thread) and its activity's local reference; the JNI calls are
    // the specification's, with their own signatures
    unsafe {
        let env = nfs_window::sdl3_sys::system::SDL_GetAndroidJNIEnv();
        let activity = nfs_window::sdl3_sys::system::SDL_GetAndroidActivity();
        if env.is_null() || activity.is_null() {
            println!("android: no JNI environment / activity from SDL: no sound device");
            return;
        }
        let new_global: unsafe extern "system" fn(*mut c_void, *mut c_void) -> *mut c_void = jni_fn(env, NEW_GLOBAL_REF);
        let delete_local: unsafe extern "system" fn(*mut c_void, *mut c_void) = jni_fn(env, DELETE_LOCAL_REF);
        let get_vm: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 = jni_fn(env, GET_JAVA_VM);
        let mut vm = std::ptr::null_mut();
        let global = new_global(env, activity);
        delete_local(env, activity);
        if get_vm(env, &mut vm) != 0 || vm.is_null() || global.is_null() {
            println!("android: the Java VM / activity reference not had: no sound device");
            return;
        }
        ndk_context::initialize_android_context(vm, global);
    }
}

/// The game, on a thread with room to run (see the module's comment).
fn run_game() -> i32 {
    match std::thread::Builder::new().name("game".into()).stack_size(64 << 20).spawn(crate::main) {
        Ok(h) => {
            if h.join().is_err() {
                println!("android: the game's thread panicked");
                return 1;
            }
            0
        }
        Err(e) => {
            println!("android: FATAL: the game's thread: {e}");
            1
        }
    }
}

/// The process's entry: SDL's activity calls it on `SDLThread` once the activity and its surface exist (`nativeRunMain`, by name).
///
/// # Safety
/// Called by SDL only, once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SDL_main(_argc: c_int, _argv: *mut *mut c_char) -> c_int {
    use nfs_window::sdl3_sys::system::{SDL_GetAndroidExternalStoragePath, SDL_GetAndroidInternalStoragePath};
    // SAFETY: plain SDL queries (they create the folders when missing)
    let internal = sdl_path(unsafe { SDL_GetAndroidInternalStoragePath() }).unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    let external = sdl_path(unsafe { SDL_GetAndroidExternalStoragePath() }).unwrap_or_else(|| internal.clone());
    let _ = std::fs::create_dir_all(&external);
    start_log(&external);
    install_signal_log();
    println!("android: internal {} external {}", internal.display(), external.display());
    for k in ["NFS_ARGS", "NFS_ENH", "NFS_MUTE"] {
        if let Some(v) = std::env::var_os(k) {
            println!("android: intent {k}={}", v.to_string_lossy());
        }
    }
    read_env_file(&external);
    set_default("HOME", &internal);
    // the data pushed by adb sit in the external files folder; a device whose external folder the app cannot read when adb wrote
    // it (an Android TV 14: the files keep the shell's owner) takes them in the internal one instead, streamed there as the app
    // through run-as (push_data.sh --internal)
    let game = if !external.join("game/GameData").is_dir() && internal.join("game/GameData").is_dir() {
        internal.join("game")
    } else {
        external.join("game")
    };
    set_default("NFS5_GAME_PATH", &game);
    let hd = external.join("hd_textures");
    // a missing folder = no pack (`NFS_HD_TEX_DIR` names the pack's root)
    set_default("NFS_HD_TEX_DIR", &hd);
    set_default("NFS_PHOTO_DIR", external.join("photos"));
    // the winit build's own pipeline cache (`NFS_PIPELINE_CACHE`); the game's shader cache took its place (`nfs_renderer::shader_cache`)
    let _ = std::fs::remove_dir_all(internal.join("pipeline_cache"));
    let _ = std::env::set_current_dir(&external);
    println!(
        "android: game data {} (GameData there: {}), HD pack {} (there: {})",
        game.display(),
        game.join("GameData").is_dir(),
        hd.display(),
        hd.is_dir()
    );
    // no data yet: the game's start shows the first-start setup screen (`setup/`: the system's file picker, or a receive over the network)
    // and installs into the folder above
    if !Path::new(&std::env::var_os("NFS5_GAME_PATH").unwrap_or_default()).join("GameData").is_dir() {
        println!("android: no game data in {} yet: the setup screen takes the player through getting it", game.display());
    }
    init_ndk_context();
    let rc = run_game();
    // `main` returns when the run ends: the process goes with it (the game's statics are made once a process), so the next start is a
    // fresh one
    std::process::exit(rc);
}
