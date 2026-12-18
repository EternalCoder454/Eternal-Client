// Per-thread-heap allocator (see Cargo.toml): keeps the chunk-mesh worker
// pool's cross-thread Vec churn from serializing on the system heap's global
// lock and stalling the main thread.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The app's name as shown to the user. Eternal Client is a fork of Pomme
/// (https://github.com/PommeMC/Client); crate and module names keep Pomme's so
/// upstream changes merge cleanly.
pub use eternal_client_core::APP_NAME;
/// The title screen's wordmark.
pub use eternal_client_core::WORDMARK;
mod app;
use eternal_client_services::display_mode;
use eternal_input::input;
mod args;
use eternal_client_core::benchmark;
use eternal_input::chat_component;
// Eternal: in eternal-core (2026-12-15)
// Eternal: in eternal-resources Eternal: its own crate (2026-12-15)
// Eternal: in eternal-text (2026-12-15), plus the client's key names
#[cfg(feature = "cpu-bench")]
mod cpu_bench;
// Eternal: in eternal-game (2026-12-15)
#[cfg(feature = "test-harness")]
mod harness;
mod headless;
// Eternal: the languages the Language screen offers.
// Eternal: crash reports, offered on the next launch.
// Eternal
// Eternal: its own crate (2026-12-15)
use eternal_client_services::{crash_report, logging};
// Eternal: shrinks collections left mostly empty by an unload.
// Eternal: opening a world's plugins is singleplayer-only.
// Eternal: in eternal-game (2026-12-15)
use eternal_game::particle; // Eternal: in eternal-game (2026-12-15)
use eternal_game::physics; // Eternal: in eternal-game (2026-12-15)
use eternal_net_client::net;
// Eternal: the Modrinth pack browser's data side (API, installs, markdown).
// Eternal: its own crate (2026-12-15)
// Eternal: main-thread particle timing for test builds.
// Eternal: in eternal-render (2026-12-15) Eternal: in eternal-game (2026-12-15)
use eternal_render::renderer; // Eternal: in eternal-render (2026-12-15)
// Eternal: in eternal-render (2026-12-15) Eternal: its own crate (2026-12-15)
// Eternal: in eternal-world (2026-12-15) Eternal: in eternal-game (2026-12-15)
mod sky_probe; // Eternal
#[cfg(test)]
mod test_util;
use std::path::PathBuf;
use std::sync::Arc;

// Eternal
use eternal_client_core::{ui, world};
use eternal_client_services::update;
use eternal_core::version; // Eternal: in eternal-core (2026-12-15)
// Eternal: in eternal-game (2026-12-15)
use eternal_game::user; // Eternal: in eternal-game (2026-12-15)
use pomme_protocol::ProtocolVersion;
use pomme_protocol::version::{NATIVE, VERSIONS};
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

use crate::app::App;
pub use crate::args::{LAUNCH_FILE, LaunchArgs};
pub use crate::logging::install_panic_hook;
use crate::user::UserData;

/// macOS has no system Vulkan: releases ship MoltenVK beside the binary,
/// and the loader only finds it through its manifest.
#[cfg(target_os = "macos")]
fn use_bundled_moltenvk() {
    if std::env::var_os("VK_ICD_FILENAMES").is_some()
        || std::env::var_os("VK_DRIVER_FILES").is_some()
    {
        return;
    }
    let Some(icd) = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("MoltenVK_icd.json")))
        .filter(|icd| icd.exists())
    else {
        return;
    };
    // SAFETY: the first thing `run` does, before it starts any thread.
    unsafe { std::env::set_var("VK_ICD_FILENAMES", icd) };
}

/// What differs per platform at startup.
pub struct Platform {
    /// Replaces the per-user data directory; Android passes its app storage.
    pub data_root: Option<PathBuf>,
    #[cfg(target_os = "android")]
    pub android_app: AndroidApp,
}

pub fn run(args: LaunchArgs, platform: Platform) {
    // mimalloc v3 holds freed memory for a second before returning it to the
    // OS, so a chunk-load spike lingers; 10 ms (v2's default) returns it
    // promptly without purging on every free. The bindings don't name
    // `mi_option_purge_delay`; it is option 15 in both v2 and v3.
    unsafe { libmimalloc_sys::mi_option_set(15, 10) };
    #[cfg(target_os = "macos")]
    use_bundled_moltenvk();
    #[cfg(target_os = "linux")]
    renderer::rhi::vulkan::gpu_profile::opt_into_mesa_anti_lag(); // Eternal
    if let Some(root) = platform.data_root {
        pomme_dirs::set_root(root);
    }

    // Ahead of logging, which writes into the folders this moves.
    if args.owns_data_folder()
        && let Err(e) = pomme_dirs::migrate()
    {
        eprintln!("Couldn't move the old .pomme folder: {e}");
    }
    #[cfg(target_os = "android")]
    if let Ok(mut app) = util::ANDROID_APP.write() {
        *app = Some(platform.android_app.clone());
    }

    #[cfg(feature = "cpu-bench")]
    if args.cpu_bench.is_some() || args.mesh_hash {
        let version = args.version.as_deref().unwrap_or(NATIVE.name);
        let data_dirs = args.data_dirs(version);
        std::process::exit(match &args.cpu_bench {
            Some(filter) => cpu_bench::run(version, &data_dirs, filter.as_deref()),
            None => cpu_bench::mesh_hash(version, &data_dirs),
        });
    }

    update::clean_up();
    // Eternal: the block atlas packs the particles' sprites.
    renderer::chunk::atlas::set_extra_sprites(|| particle::atlas_sprites().collect());
    // Eternal: text shows the default key bindings' keys.
    chat_component::set_default_key_names(app::input::KeyBindings::defaults());
    // Eternal: touch picks hotbar slots where the HUD (and Raised) put them.
    app::input::touch::set_hotbar_hit_test(ui::hud::hotbar_slot_at);
    // Eternal: custom item texture rules read names in the client's language.
    world::block::cit::set_plain_text(|component| {
        use chat_component::ComponentText;
        component.plain_text()
    });
    let check_for_update = update::enabled(args::wants_update(&args));
    std::thread::spawn(pomme_item::defaults::prewarm);

    // Bare launches take the newest joinable version, skipping any staged one.
    let default_version = VERSIONS
        .iter()
        .find(|v| net::translate::joinable(v.protocol))
        .unwrap_or(&NATIVE);
    let version = args.version.as_deref().unwrap_or(default_version.name);

    let resolved_version = ProtocolVersion::from_name(version);
    match resolved_version {
        Some(v) => version::set_selected_protocol(v.protocol),
        None => {
            eprintln!(
                "{version} is not currently supported. Supported versions: {}",
                VERSIONS
                    .iter()
                    .map(|v| v.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            #[cfg(not(debug_assertions))]
            std::process::exit(1);
        }
    }

    let data_dirs = args.data_dirs(version);
    // Eternal: GPU pipelines cached between runs.
    renderer::rhi::vulkan::pipeline_cache::set_dir(data_dirs.cache_dir.clone());
    // Eternal: what you sent in chat, kept between runs.
    ui::chat_extras::set_dir(data_dirs.game_dir.clone());
    // Eternal: locked hotbar slots, kept between runs.
    ui::item_extras::set_dir(data_dirs.game_dir.clone());
    // Eternal: where a crash writes its report.
    crash_report::set_dir(data_dirs.game_dir.clone());

    // Eternal: `--instance`, `--mute`, `--window-title` and the like.
    let extras = args.extras();
    let log_dir = data_dirs.game_dir.join("logs");
    // Eternal: a game folder that can't be written (an unplugged drive, a
    // read-only place) is said in a message; it panicked here, which a
    // Windows build shows as nothing at all.
    if let Err(e) = std::fs::create_dir_all(&log_dir) {
        let text = format!(
            "Eternal Client can't write to its folder, so it has to close.\n\n{}\n{e}\n\n\
             Check that the drive is connected and the folder isn't read-only.",
            data_dirs.game_dir.display()
        );
        eprintln!("{text}");
        app::show_error_dialog(&text);
        std::process::exit(1);
    }
    let _guard = logging::init(&log_dir, extras.instance.as_deref());
    // Eternal: `ETERNAL_SLOW_FRAMES=<ms>` logs what each slower frame did.
    if let Some(threshold) = eternal_core::slow_frames::init() {
        tracing::info!("Logging frames slower than {threshold:?} (ETERNAL_SLOW_FRAMES)");
    }
    if extras.instance.is_some() {
        eternal_client_services::disk_writer::set_read_only();
    } else if !logging::is_primary_instance() {
        // Eternal: a second window on the same folder read the server list
        // and settings once and saved them over the first window's changes;
        // it now leaves the files to the first, as `--instance` does.
        tracing::warn!(
            "Another Eternal Client is running from this folder; this one won't save settings or servers"
        );
        eternal_client_services::disk_writer::set_read_only();
    }
    if extras.mute {
        ui::menu::mute_this_run();
    }
    extras.set();
    #[cfg(target_os = "ios")]
    for dir in [
        &data_dirs.assets_dir,
        &data_dirs.versions_dir,
        &data_dirs.cache_dir,
    ] {
        util::exclude_from_backup(dir);
    }

    // Warm the selected immutable block-state table before app startup.
    let protocol = resolved_version.map(|v| v.protocol).unwrap_or_else(|| {
        tracing::warn!(
            "no block-state data for version {version}, using {} — expect state drift",
            NATIVE.name
        );
        NATIVE.protocol
    });
    let _ = world::block::BlockStateTable::for_protocol(protocol);

    data_dirs.ensure_game_dir().ok();
    tracing::info!("Installation directory: {}", data_dirs.game_dir.display());
    // Eternal: voice settings live with the rest of this launch's settings,
    // not always in the default profile (a test run read and could write
    // the player's own).
    eternal_net_client::voice::settings::set_profile_dir(data_dirs.game_dir.clone());
    if let Some(cpus) = eternal_core::cores::pinned() {
        tracing::info!("Kept on the CPU's performance cores ({cpus})");
    }

    // A single connection needs only a few async workers; the default runtime
    // spawns one per core and floods them decoding the chunk-load burst,
    // starving the render/mesh threads. Cap it so those cores stay free.
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            // Eternal: packets decode here, and items, components and NBT
            // nest up to 2048 deep (past vanilla's 512, for modded
            // servers); the 2 MiB default left that recursion close to
            // the edge in debug builds. Address space, not memory.
            .thread_stack_size(8 << 20)
            .enable_all()
            .build()
            .expect("Failed to create tokio runtime"),
    );
    {
        let _runtime = rt.enter();
        eternal_net_client::net::chat_security::ProfileKeyServices::prefetch();
    }

    let quick_play = args.quick_play().or_else(|| {
        args.chunk_bench.map(|_| {
            app::QuickPlay::Singleplayer(benchmark::bench_world(&data_dirs.game_dir, version))
        })
    });
    if args.headless
        && let Some(rd) = args.chunk_bench
    {
        let play = quick_play.expect("a chunk bench always has a world");
        let user = headless::user(&args, &play, &data_dirs.game_dir, &rt);
        std::process::exit(headless::run(rd, play, user, version, &data_dirs, &rt));
    }

    let window_size = winit::dpi::LogicalSize::new(args.width(), args.height());
    let preferred_account = args.account.clone();
    let (user, require_account) = UserData::for_launch(
        args.username,
        args.uuid,
        args.access_token,
        // Eternal: a harness build plays as its script's offline player
        // even when optimized, so timing runs can use a release build.
        (cfg!(not(debug_assertions)) && !cfg!(feature = "test-harness")) || args.signed_in,
        cfg!(mobile),
    );

    // Eternal: Discord's presence starts from the first frame, once the
    // settings say whether it is wanted (`AppCore::tick_discord`).
    let presence = None;

    let mut app = App::new(
        version.to_owned(),
        data_dirs,
        rt,
        presence,
        user,
        quick_play,
        window_size,
    )
    .with_chunk_bench(args.chunk_bench);
    // Eternal: one window updates; two replaced the same files at once.
    if check_for_update && logging::is_primary_instance() {
        app.check_for_update();
    }
    if !args.no_plugins && args.chunk_bench.is_none() {
        app.load_plugins();
    }
    if require_account {
        app.require_account(preferred_account);
    }
    #[cfg(feature = "test-harness")]
    {
        if let Some(path) = &args.capture_frames
            && let Err(e) = eternal_net_client::net::capture::start(path)
        {
            tracing::error!("Couldn't record frames into {}: {e}", path.display());
            std::process::exit(2);
        }
        let harness = crate::harness::Harness::from_args(
            args.harness_port,
            args.harness_script,
            args.harness_out,
        )
        .unwrap_or_else(|e| {
            tracing::error!("{e}");
            std::process::exit(2);
        });
        app = app.with_harness(harness);
    }
    #[cfg(target_os = "android")]
    let event_loop = {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        winit::event_loop::EventLoop::builder()
            .with_android_app(platform.android_app)
            .build()
    };
    #[cfg(not(target_os = "android"))]
    let event_loop = winit::event_loop::EventLoop::new();
    if let Err(e) = event_loop
        .map_err(Into::into)
        .and_then(|event_loop| app.run(event_loop))
    {
        tracing::error!("Fatal: {e}");
        // Eternal: a Windows build has no console to show the log line.
        app::show_error_dialog(&format!(
            "Eternal Client couldn't start its window system, so it has to close.\n\n{e}"
        ));
        std::process::exit(1);
    }
    let code = app.chunk_bench_exit_code();
    #[cfg(feature = "test-harness")]
    let code = app.harness_exit_code().or(code);
    // Dropped first, so the distant terrain thread is told to write what it
    // kept; then waited for, the window already gone.
    drop(app);
    eternal_terrain::distant::worker::wait_for_stopped(std::time::Duration::from_secs(30));
    if let Some(code) = code {
        std::process::exit(code);
    }
}
